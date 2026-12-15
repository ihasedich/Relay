use crate::app::{ConnectionState, RelayApp, Screen};
use crate::theme::{
    self, aligned_row, centered_column, ease_out_quint, format_bytes, format_rate, format_uptime,
    ip_or_dots, lerp_color, paint_bolt_icon, paint_chevron,
    paint_eye_icon, paint_ping_badge, paint_provider_badge_at, paint_refresh_icon,
    paint_signal_bars,
    paint_shield_emblem_animated, ping_color, primary_action_button,
    truncate_with_ellipsis, with_alpha, ACCENT_CONNECTING, ACCENT_UNSECURED, BG_CARD, BG_CARD_ALT,
    BG_HOVER, BORDER_STRONG, BORDER_SUBTLE, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use relay_core::{Provider, ProviderFilter, Relay};

#[derive(Clone)]
struct TelemetrySnapshot {
    exit_ip: Option<String>,
    local_v4: String,
    endpoint: String,
    uptime_secs: u64,
    rx_bytes: u64,
    tx_bytes: u64,
    rx_rate_bps: f64,
    tx_rate_bps: f64,
    last_handshake_epoch_secs: u64,
}

pub(super) struct HeroLayout {
    pub top_pad: f32,
    pub diameter: f32,
    pub label_y: f32,
    pub compact: bool,
}

pub(super) fn hero_layout(height: f32, telemetry_t: f32, card: &relay_core::TunnelCardConfig) -> HeroLayout {
    let rows = u8::from(card.show_exit_ip)
        + u8::from(card.show_local_ip)
        + u8::from(card.show_entry_ip);
    let traffic_h = if card.show_speeds || card.show_totals { 38.0 } else { 0.0 };
    let card_h = 56.0 + 22.0 * f32::from(rows) + traffic_h;
    let compact = height < 380.0;
    let resting_pad = ((height - 218.0) * 0.44).max(16.0);
    let expanded_pad = (resting_pad - card_h * 0.44).max(if compact { 5.0 } else { 16.0 });
    let top_pad = egui::lerp(resting_pad..=expanded_pad, telemetry_t);
    let diameter = if compact { egui::lerp(96.0..=60.0, telemetry_t) } else { 96.0 };
    let label_y = top_pad + diameter + if compact { 36.0 } else { 58.0 };
    HeroLayout { top_pad, diameter, label_y, compact }
}

/// Renders the customizable obsidian hero canvas with World Map / Ambient / Topo background.
pub fn render_dashboard_hero(app: &mut RelayApp, ui: &mut Ui, surface: Color32) {
    let available = ui.available_rect_before_wrap();
    let reduced = app.persisted.settings.reduce_motion;
    let time = if reduced { 0.0 } else { ui.input(|i| i.time) };
    let accent = app.accent();

    let (status_label, target_status_color, is_connected, is_connecting) = match &app.connection {
        ConnectionState::Connected { .. } => ("Secured", accent, true, false),
        ConnectionState::Connecting { .. } => ("Connecting", ACCENT_CONNECTING, false, true),
        ConnectionState::Disconnected if app.finding_fastest => {
            ("Finding fastest", ACCENT_CONNECTING, false, true)
        }
        ConnectionState::Disconnected => ("Unsecured", ACCENT_UNSECURED, false, false),
    };
    if is_connecting && !reduced {
        ui.ctx().request_repaint();
    } else if is_connected {
        // Keep uptime current without running an idle animation loop on other screens.
        let interval = if reduced { 1000 } else { 33 };
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(interval));
    }
    let status_color = theme::smooth_color(
        ui.ctx(),
        egui::Id::new("hero_status_col"),
        target_status_color,
        0.24,
    );
    let emblem_accent = if is_connected { status_color } else { accent };

    let active_relay = app.active_or_selected_relay();

    let map_mode = app.persisted.settings.background_style == relay_core::BackgroundStyle::WorldMap;
    let relay_coords = active_relay.filter(|_| map_mode).and_then(Relay::effective_coords);

    let card_cfg = &app.persisted.settings.tunnel_card;
    let hide_ips = app.persisted.settings.hide_ips;

    let telemetry_open = is_connected && card_cfg.visible;
    let telemetry_id = ui.id().with("telemetry");
    let telemetry_t = theme::reveal_progress(ui.ctx(), telemetry_id, telemetry_open, 0.20);
    let telemetry_cache_id = egui::Id::new("dash_last_telemetry");
    let display_telemetry: Option<TelemetrySnapshot> = match &app.connection {
        ConnectionState::Connected {
            config,
            exit_ip,
            connected_at,
            rx_bytes,
            tx_bytes,
            rx_rate_bps,
            tx_rate_bps,
            last_handshake_epoch_secs,
            ..
        } if telemetry_open => {
            let local_v4 = config
                .address_v4
                .split('/')
                .next()
                .unwrap_or(&config.address_v4)
                .to_string();
            let snap = TelemetrySnapshot {
                exit_ip: exit_ip.clone(),
                local_v4,
                endpoint: format!("{}:{}", config.endpoint_ip, config.endpoint_port),
                uptime_secs: connected_at.elapsed().as_secs(),
                rx_bytes: *rx_bytes,
                tx_bytes: *tx_bytes,
                rx_rate_bps: *rx_rate_bps,
                tx_rate_bps: *tx_rate_bps,
                last_handshake_epoch_secs: *last_handshake_epoch_secs,
            };
            ui.ctx()
                .data_mut(|d| d.insert_temp(telemetry_cache_id, snap.clone()));
            Some(snap)
        }
        _ if telemetry_t > 0.0 => ui
            .ctx()
            .data(|d| d.get_temp::<TelemetrySnapshot>(telemetry_cache_id)),
        _ => None,
    };

    // The power button and details move on one timeline, not two competing tweens.
    let HeroLayout { top_pad, diameter, compact, label_y } =
        hero_layout(available.height(), telemetry_t, card_cfg);
    let col_w = (available.width() - 32.0).clamp(240.0, 420.0);
    let shield_center = Pos2::new(available.center().x, available.top() + top_pad + diameter * 0.5);

    let map_zoom = if map_mode {
        theme::reveal_progress(ui.ctx(), ui.id().with("map_zoom"), is_connected, 0.24)
    } else {
        0.0
    };
    theme::Background {
        effects: app.persisted.settings.background_effects,
        accent: emblem_accent,
        surface,
        connected: is_connected,
        relay_coords,
        zoom: map_zoom,
    }.paint(
        ui.painter(),
        available,
        shield_center,
        app.persisted.settings.background_style,
        1.0,
        available.top() + label_y,
    );

    let mut toggle_hide_ips = false;
    let mut medallion_clicked = false;
    let mut open_locations = false;

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(top_pad);
            let (shield_rect, shield_resp) =
                ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
            let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                shield_resp.id.with("h"),
                shield_resp.hovered(),
                0.15,
            ));
            let down = shield_resp.is_pointer_button_down_on();
            let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                shield_resp.id.with("p"),
                down,
                if down { 0.06 } else { 0.16 },
            ));
            paint_shield_emblem_animated(
                ui.painter(),
                shield_rect,
                status_color,
                emblem_accent,
                is_connected,
                is_connecting,
                hover_t,
                press_t,
                time,
            );
            theme::focus_ring(ui, &shield_resp);
            let shield_tip = if is_connected {
                "Disconnect"
            } else if is_connecting {
                "Cancel"
            } else if active_relay.is_none() {
                "Select location"
            } else {
                "Connect"
            };
            if shield_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(shield_tip)
                .clicked()
            {
                medallion_clicked = true;
            }

            ui.add_space(if compact { 4.0 } else { 14.0 });

            // 2. Clean borderless status dot + 1-word status
            paint_centered_status_row(
                ui,
                status_label,
                status_color,
                is_connected || is_connecting,
                time,
            );

            ui.add_space(if compact { 2.0 } else { 4.0 });

            // 3. Bold Country + single crisp inline subtitle (`[MV] Düsseldorf · de-dus-wg-101`)
            if let Some(relay) = active_relay {
                ui.label(
                    egui::RichText::new(&relay.country_name)
                        .size(if compact { 22.0 } else { 28.0 })
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(if compact { 2.0 } else { 6.0 });
                let city = if !relay.city.is_empty()
                    && !relay.city.eq_ignore_ascii_case(&relay.country_name)
                {
                    Some(relay.city.as_str())
                } else {
                    None
                };
                let relay_ping = app.relay_ping_ms(relay);
                if paint_centered_location_subtitle(
                    ui,
                    relay.provider,
                    city,
                    &relay.display_label,
                    relay_ping,
                ) {
                    open_locations = true;
                }
            } else {
                ui.label(
                    egui::RichText::new(if app.relays_loading {
                        "Loading servers..."
                    } else {
                        "Select location"
                    })
                    .size(22.0)
                    .strong()
                    .color(TEXT_PRIMARY),
                );
            }

            // Never stack a closing progress box on top of the incoming details.
            if is_connecting && telemetry_t == 0.0 {
                let stage = match &app.connection {
                    ConnectionState::Connecting { stage, .. } if !stage.is_empty() => stage.as_str(),
                    _ if app.finding_fastest => "Measuring server latency…",
                    _ => "Connecting…",
                };
                ui.add_space(16.0);
                ui.label(egui::RichText::new(stage).size(12.5).color(TEXT_SECONDARY));
            }

            theme::reveal_body(
                ui,
                telemetry_id,
                telemetry_t,
                |ui| {
                    let Some(snap) = &display_telemetry else {
                        return;
                    };
                    ui.add_space(if compact { 8.0 } else { 16.0 });
                    egui::Frame::new()
                        .fill(with_alpha(BG_CARD, 230))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(11))
                        .inner_margin(egui::Margin::symmetric(13, if compact { 7 } else { 10 }))
                        .show(ui, |ui| {
                            ui.set_width((col_w - 26.0).max(220.0));

                            // Card Header: Tunnel  [Eye toggle]   [Handshake · 01:18]
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Tunnel")
                                        .size(11.5)
                                        .strong()
                                        .color(TEXT_SECONDARY),
                                );

                                let (eye_rect, eye_resp) = ui.allocate_exact_size(
                                    Vec2::new(22.0, 18.0),
                                    if telemetry_open {
                                        Sense::click()
                                    } else {
                                        Sense::hover()
                                    },
                                );
                                if ui.is_rect_visible(eye_rect) {
                                    let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                                        eye_resp.id.with("h"),
                                        telemetry_open && eye_resp.hovered(),
                                        0.14,
                                    ));
                                    let down =
                                        telemetry_open && eye_resp.is_pointer_button_down_on();
                                    let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                                        eye_resp.id.with("p"),
                                        down,
                                        if down { 0.06 } else { 0.14 },
                                    ));
                                    let scale = 1.0 - 0.08 * press_t;
                                    let draw_rect = Rect::from_center_size(
                                        eye_rect.center(),
                                        eye_rect.size() * scale,
                                    );
                                    if hover_t > 0.01 || press_t > 0.01 {
                                        ui.painter().rect_filled(
                                            draw_rect,
                                            CornerRadius::same(5),
                                            with_alpha(
                                                TEXT_SECONDARY,
                                                (hover_t * 28.0 + press_t * 16.0) as u8,
                                            ),
                                        );
                                    }
                                    paint_eye_icon(
                                        ui.painter(),
                                        draw_rect.center(),
                                        5.5 * scale,
                                        hide_ips,
                                        lerp_color(
                                            if hide_ips { accent } else { TEXT_DIM },
                                            TEXT_PRIMARY,
                                            hover_t,
                                        ),
                                    );
                                }
                                theme::focus_ring(ui, &eye_resp);
                                if telemetry_open
                                    && eye_resp
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(if hide_ips {
                                            "Show IPs"
                                        } else {
                                            "Hide IPs"
                                        })
                                        .clicked()
                                {
                                    toggle_hide_ips = true;
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if card_cfg.show_uptime {
                                        let uptime = format_uptime(snap.uptime_secs);
                                        ui.label(
                                            egui::RichText::new(uptime)
                                                .size(11.0)
                                                .monospace()
                                                .color(accent),
                                        );
                                    }
                                    if card_cfg.show_handshake && snap.last_handshake_epoch_secs > 0
                                    {
                                        let lbl = if card_cfg.show_uptime {
                                            "Handshake ·"
                                        } else {
                                            "Handshake"
                                        };
                                        ui.label(
                                            egui::RichText::new(lbl).size(10.0).color(TEXT_DIM),
                                        );
                                    }
                                });
                            });

                            if card_cfg.show_exit_ip {
                                address_row(
                                    ui,
                                    "Exit IP",
                                    "Public IP seen by sites reached through the VPN",
                                    snap.exit_ip.as_deref(),
                                    hide_ips,
                                );
                            }
                            if card_cfg.show_local_ip {
                                address_row(
                                    ui,
                                    "Tunnel IP",
                                    "Private address assigned to this device inside the VPN",
                                    Some(&snap.local_v4),
                                    hide_ips,
                                );
                            }
                            if card_cfg.show_entry_ip {
                                address_row(
                                    ui,
                                    "VPN server",
                                    "WireGuard server address and port",
                                    Some(&snap.endpoint),
                                    hide_ips,
                                );
                            }
                            if app.persisted.settings.split_tunnel_enabled {
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new("Split tunneling on").size(11.0).color(accent));
                            }

                            // Live speeds and totals
                            if card_cfg.show_speeds || card_cfg.show_totals {
                                ui.add_space(5.0);
                                ui.separator();
                                ui.add_space(5.0);

                                let rx_str = match (card_cfg.show_speeds, card_cfg.show_totals) {
                                    (true, true) => format!(
                                        "RX {} ({})",
                                        format_rate(snap.rx_rate_bps),
                                        format_bytes(snap.rx_bytes)
                                    ),
                                    (true, false) => format!("RX {}", format_rate(snap.rx_rate_bps)),
                                    (false, true) => format!("RX {}", format_bytes(snap.rx_bytes)),
                                    (false, false) => String::new(),
                                };
                                let tx_str = match (card_cfg.show_speeds, card_cfg.show_totals) {
                                    (true, true) => format!(
                                        "TX {} ({})",
                                        format_rate(snap.tx_rate_bps),
                                        format_bytes(snap.tx_bytes)
                                    ),
                                    (true, false) => format!("TX {}", format_rate(snap.tx_rate_bps)),
                                    (false, true) => format!("TX {}", format_bytes(snap.tx_bytes)),
                                    (false, false) => String::new(),
                                };

                                ui.horizontal_wrapped(|ui| {
                                    for (text, color) in [(rx_str, TEXT_PRIMARY), (tx_str, TEXT_SECONDARY)] {
                                        ui.label(egui::RichText::new(text).size(11.5).monospace().color(color));
                                    }
                                });
                            }
                        });
                },
            );
        });
    });

    if open_locations {
        app.navigate(Screen::Locations);
    } else if medallion_clicked {
        match &app.connection {
            ConnectionState::Connected { .. } | ConnectionState::Connecting { .. } => {
                app.disconnect();
            }
            ConnectionState::Disconnected if app.finding_fastest => {
                app.disconnect();
            }
            ConnectionState::Disconnected => {
                if let Some(relay) = active_relay {
                    if app.persisted.is_logged_in(relay.provider) {
                        app.connect_to_relay(relay.clone());
                    } else {
                        app.navigate(Screen::Accounts);
                    }
                } else {
                    app.navigate(Screen::Locations);
                }
            }
        }
    } else if toggle_hide_ips {
        app.persisted.settings.hide_ips = !app.persisted.settings.hide_ips;
        app.save_state();
    }
}

fn address_row(ui: &mut Ui, label: &str, hint: &str, address: Option<&str>, hidden: bool) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new(label).size(12.0).color(TEXT_SECONDARY))
            .on_hover_text(hint);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(address) = address {
                ip_or_dots(ui, address, hidden, 12.0, TEXT_PRIMARY);
            } else {
                ui.label(egui::RichText::new("Checking…").size(12.0).color(TEXT_DIM));
            }
        });
    });
}

/// Renders the bottom action dock inside its own TopBottomPanel, strictly centered at ANY
/// window width (including 1440p/4K maximized windows) via pure `f32` `centered_column`.
pub fn render_dashboard_dock(app: &mut RelayApp, ui: &mut Ui) {
    let top_y = ui.cursor().top();
    let full_rect = ui.max_rect();
    let accent = app.accent();
    ui.painter().line_segment(
        [
            Pos2::new(full_rect.left(), top_y),
            Pos2::new(full_rect.right(), top_y),
        ],
        Stroke::new(1.0_f32, BORDER_SUBTLE),
    );

    let max_dock_w = (ui.available_width() - 32.0).clamp(240.0, 440.0);

    centered_column(ui, max_dock_w, 14.0, 16.0, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 10.0);

        // Location selector and fastest server
        let selected = app.selected_relay();
        let selected_ping = selected.and_then(|r| app.relay_ping_ms(r));
        let fastest_preview_ms = app
            .current_fastest_relay(ProviderFilter::All)
            .map(|(_, ms)| ms);
        let mut open_locations = false;
        let mut trigger_fastest = false;

        aligned_row(ui, max_dock_w, 50.0, |ui| {
            let gap = 8.0;
            let fastest_w = 96.0;
            ui.spacing_mut().item_spacing.x = gap;
            let loc_w = (max_dock_w - fastest_w - gap).max(130.0);
            if switch_location_button(ui, selected, selected_ping, loc_w).clicked() {
                open_locations = true;
            }
            if fastest_connect_button(
                ui,
                fastest_w,
                fastest_preview_ms,
                app.finding_fastest,
                accent,
            )
            .clicked()
            {
                trigger_fastest = true;
            }
        });

        // Keep action targets stable while connection state changes.
        let is_connected = matches!(&app.connection, ConnectionState::Connected { .. });
        let is_connecting =
            matches!(&app.connection, ConnectionState::Connecting { .. }) || app.finding_fastest;
        let can_connect = selected.is_some();

        let (label, fill, fg) = if is_connected {
            ("Disconnect", Color32::from_rgb(172, 54, 54), Color32::WHITE)
        } else if is_connecting {
            ("Cancel", theme::ACCENT_UNSECURED_BG, TEXT_PRIMARY)
        } else if can_connect {
            ("Connect", accent, theme::contrast_text_on(accent))
        } else {
            ("Select location", BG_CARD_ALT, TEXT_PRIMARY)
        };
        let fill = theme::smooth_color(ui.ctx(), egui::Id::new("dock_action_base"), fill, 0.16);
        let mut primary_clicked = false;
        let mut reconnect_clicked = false;

        ui.horizontal(|ui| {
            let main_w = ui.available_width() - if is_connected { 52.0 } else { 0.0 };
            ui.allocate_ui(Vec2::new(main_w, 44.0), |ui| {
                primary_clicked = primary_action_button(ui, label, fill, fg, true).clicked();
            });
            if is_connected {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
                let hover = ui.ctx().animate_bool(resp.id, resp.hovered());
                ui.painter().rect(
                    rect,
                    CornerRadius::same(10),
                    lerp_color(BG_CARD_ALT, BG_HOVER, hover),
                    Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover)),
                    StrokeKind::Inside,
                );
                paint_refresh_icon(ui.painter(), rect.center(), 7.2, 0.0, TEXT_PRIMARY);
                theme::focus_ring(ui, &resp);
                reconnect_clicked = resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Reconnect").clicked();
            }
        });

        if open_locations {
            app.navigate(Screen::Locations);
        } else if trigger_fastest {
            if app.finding_fastest {
                app.disconnect();
            } else {
                app.connect_fastest(ProviderFilter::All);
            }
        } else if primary_clicked && (is_connected || is_connecting) {
            app.disconnect();
        } else if primary_clicked || reconnect_clicked {
            if let Some(relay) = selected {
                app.connect_to_relay(relay.clone());
            } else {
                app.navigate(Screen::Locations);
            }
        }
    });
}

/// Minimal borderless status indicator: glowing dot + 1-word status (`Secured` / `Connecting` / `Unsecured`).
fn paint_centered_status_row(
    ui: &mut Ui,
    label: &str,
    color: Color32,
    live_pulse: bool,
    time: f64,
) {
    let font = FontId::new(12.5, FontFamily::Proportional);
    let text_col = lerp_color(TEXT_PRIMARY, color, 0.72);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_col);
    let dot_d = 6.0;
    let gap = 7.0;
    let total_w = dot_d + gap + galley.size().x + 4.0;
    let row_h = 20.0;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let dot_center = Pos2::new(rect.left() + 2.0 + dot_d * 0.5, rect.center().y);
        let pulse_t = ui.ctx().animate_bool_with_time(
            egui::Id::new("hero_status_pulse"),
            live_pulse,
            0.20,
        );
        let p = ((time * 2.2).sin() as f32) * 0.5 + 0.5;
        let halo_r = 4.8 + pulse_t * (0.2 + p * 1.5);
        ui.painter()
            .circle_filled(dot_center, halo_r, with_alpha(color, 44));
        ui.painter().circle_filled(dot_center, dot_d * 0.5, color);

        let text_pos = Pos2::new(
            rect.left() + 2.0 + dot_d + gap,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, text_col);
    }
}

/// Clean borderless location subtitle: `[MV] Düsseldorf · de-dus-wg-101`.
/// Subtle hover tint invites clicking to open Locations without duplicating the dock button.
fn paint_centered_location_subtitle(
    ui: &mut Ui,
    provider: Provider,
    city: Option<&str>,
    host: &str,
    ping_ms: Option<u32>,
) -> bool {
    let subtitle = match city {
        Some(c) => format!("{c} · {host}"),
        None => host.to_string(),
    };
    let font = FontId::new(12.2, FontFamily::Proportional);
    let sep_galley = ping_ms.map(|_| {
        ui.painter()
            .layout_no_wrap("·".to_string(), font.clone(), TEXT_DIM)
    });
    let ping_info = ping_ms.map(|ms| {
        let col = ping_color(ms);
        let g = ui.painter().layout_no_wrap(
            format!("{ms} ms"),
            FontId::new(11.5, FontFamily::Proportional),
            col,
        );
        (ms, g, col)
    });

    let badge_w = if provider.short_tag().len() <= 2 {
        24.0
    } else {
        28.0
    };
    let badge_h: f32 = 16.0;
    let pad_x = 8.0;
    let gap = 7.0;
    let sep_gap = 6.0;
    let bars_w = 9.2;
    let bars_gap = 4.0;
    let ping_extra = match (&sep_galley, &ping_info) {
        (Some(sg), Some((_, pg, _))) => {
            sep_gap + sg.size().x + sep_gap + bars_w + bars_gap + pg.size().x
        }
        _ => 0.0,
    };
    let max_w = ui.available_width() - 2.0 * pad_x - badge_w - gap - ping_extra;
    let clipped = truncate_with_ellipsis(ui.painter(), &subtitle, &font, max_w);
    let galley = ui.painter().layout_no_wrap(clipped, font, TEXT_SECONDARY);
    let total_w = pad_x + badge_w + gap + galley.size().x + ping_extra + pad_x;
    let row_h = 24.0;

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.14),
        );
        let down = resp.is_pointer_button_down_on();
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.14 },
        ));
        let draw_rect =
            Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.02 * press_t));
        if hover_t > 0.01 || press_t > 0.01 {
            ui.painter().rect_filled(
                draw_rect,
                CornerRadius::same(7),
                with_alpha(BG_HOVER, (hover_t * 120.0 + press_t * 40.0) as u8),
            );
        }

        let cy = draw_rect.center().y;
        let (fg, pbg) = theme::provider_colors(provider);
        let badge_rect = Rect::from_center_size(
            Pos2::new(draw_rect.left() + pad_x + badge_w * 0.5, cy),
            Vec2::new(badge_w, badge_h),
        );
        paint_provider_badge_at(ui.painter(), badge_rect, provider, fg, pbg);

        let text_col = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t * 0.75);
        let text_x = badge_rect.right() + gap;
        let text_w = galley.size().x;
        ui.painter().galley(
            Pos2::new(text_x, cy - galley.size().y * 0.5),
            galley,
            text_col,
        );

        if let (Some(sg), Some((ms, pg, pcol))) = (sep_galley, ping_info) {
            let sep_x = text_x + text_w + sep_gap;
            let sep_w = sg.size().x;
            ui.painter()
                .galley(Pos2::new(sep_x, cy - sg.size().y * 0.5), sg, TEXT_DIM);

            let bars_x = sep_x + sep_w + sep_gap;
            paint_signal_bars(ui.painter(), bars_x, cy, ms);

            ui.painter().galley(
                Pos2::new(bars_x + bars_w + bars_gap, cy - pg.size().y * 0.5),
                pg,
                pcol,
            );
        }
    }

    theme::focus_ring(ui, &resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(subtitle)
        .clicked()
}

fn switch_location_button(
    ui: &mut Ui,
    selected: Option<&Relay>,
    ping_ms: Option<u32>,
    width: f32,
) -> egui::Response {
    let desired = Vec2::new(width, 50.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    if ui.is_rect_visible(rect) {
        let hover_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.14),
        );
        let down = resp.is_pointer_button_down_on();
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.14 },
        ));
        let bg = lerp_color(
            lerp_color(BG_CARD, BG_HOVER, hover_t),
            Color32::from_rgb(36, 41, 56),
            press_t,
        );
        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);
        let draw_rect =
            Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.015 * press_t));

        ui.painter().rect(
            draw_rect,
            CornerRadius::same(10),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let chevron_x = draw_rect.right() - 15.0 + hover_t * 2.0;
        paint_chevron(
            ui.painter(),
            Pos2::new(chevron_x, draw_rect.center().y),
            4.8,
            0.0,
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
        );

        let mut right_limit = draw_rect.right() - 26.0;
        if let Some(ms) = ping_ms.filter(|_| width >= 240.0) {
            right_limit = paint_ping_badge(ui.painter(), right_limit, draw_rect.center().y, ms) - 8.0;
        }

        let left_x = draw_rect.left() + 12.0;
        if let Some(relay) = selected {
            let (p_fg, p_bg) = theme::provider_colors(relay.provider);
            let badge_w = if relay.provider.short_tag().len() <= 2 {
                28.0
            } else {
                32.0
            };
            let pill = Rect::from_center_size(
                Pos2::new(left_x + badge_w * 0.5, draw_rect.center().y),
                Vec2::new(badge_w, 19.0),
            );
            paint_provider_badge_at(ui.painter(), pill, relay.provider, p_fg, p_bg);

            let text_x = pill.right() + 9.0;
            let max_text_w = (right_limit - text_x).max(36.0);
            let loc_font = FontId::new(12.8, FontFamily::Proportional);
            let loc_title = truncate_with_ellipsis(
                ui.painter(),
                &relay.location_title(),
                &loc_font,
                max_text_w,
            );

            ui.painter().text(
                Pos2::new(text_x, draw_rect.center().y - 7.5),
                Align2::LEFT_CENTER,
                "Location",
                FontId::new(10.0, FontFamily::Proportional),
                TEXT_DIM,
            );
            ui.painter().text(
                Pos2::new(text_x, draw_rect.center().y + 7.5),
                Align2::LEFT_CENTER,
                loc_title,
                loc_font,
                TEXT_PRIMARY,
            );
        } else {
            ui.painter().text(
                Pos2::new(left_x, draw_rect.center().y),
                Align2::LEFT_CENTER,
                "Location",
                FontId::new(13.0, FontFamily::Proportional),
                TEXT_PRIMARY,
            );
        }
    }

    theme::focus_ring(ui, &resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn fastest_connect_button(
    ui: &mut Ui,
    width: f32,
    best_ping_ms: Option<u32>,
    finding: bool,
    accent: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 50.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.14),
        );
        let down = resp.is_pointer_button_down_on();
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.14 },
        ));
        let draw_rect =
            Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.025 * press_t));

        let active_col = if finding { ACCENT_CONNECTING } else { accent };
        let base_bg = if finding {
            with_alpha(ACCENT_CONNECTING, 28)
        } else {
            BG_CARD
        };
        let bg = lerp_color(
            lerp_color(base_bg, with_alpha(active_col, 32), hover_t),
            with_alpha(active_col, 48),
            press_t,
        );
        let border = if finding {
            ACCENT_CONNECTING.linear_multiply(0.75)
        } else {
            lerp_color(BORDER_SUBTLE, active_col.linear_multiply(0.75), hover_t.max(press_t))
        };

        ui.painter().rect(
            draw_rect,
            CornerRadius::same(10),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let bolt_col = lerp_color(active_col, TEXT_PRIMARY, hover_t * 0.35);
        let title = if finding { "Finding..." } else { "Fastest" };
        let title_font = FontId::new(12.0, FontFamily::Proportional);
        let title_g = ui
            .painter()
            .layout_no_wrap(title.to_string(), title_font.clone(), TEXT_PRIMARY);

        if let Some(ms) = best_ping_ms.filter(|_| !finding) {
            let row_w = 12.0 + 4.0 + title_g.size().x;
            let start_x = draw_rect.center().x - row_w * 0.5;
            let top_y = draw_rect.center().y - 7.0;
            paint_bolt_icon(ui.painter(), Pos2::new(start_x + 5.0, top_y), 5.5, bolt_col);
            ui.painter().text(
                Pos2::new(start_x + 14.0, top_y),
                Align2::LEFT_CENTER,
                title,
                title_font,
                TEXT_PRIMARY,
            );
            ui.painter().text(
                Pos2::new(draw_rect.center().x, draw_rect.center().y + 8.5),
                Align2::CENTER_CENTER,
                format!("{ms} ms"),
                FontId::monospace(10.0),
                ping_color(ms),
            );
        } else {
            let row_w = 12.0 + 4.0 + title_g.size().x;
            let start_x = draw_rect.center().x - row_w * 0.5;
            paint_bolt_icon(
                ui.painter(),
                Pos2::new(start_x + 5.0, draw_rect.center().y),
                5.8,
                bolt_col,
            );
            ui.painter().text(
                Pos2::new(start_x + 14.0, draw_rect.center().y),
                Align2::LEFT_CENTER,
                title,
                title_font,
                if finding { ACCENT_CONNECTING } else { TEXT_PRIMARY },
            );
        }
    }

    theme::focus_ring(ui, &resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if finding {
            "Cancel fastest server search"
        } else {
            "Auto-connect to lowest-ping server"
        })
}
