use crate::app::{ConnectionState, RelayApp, Screen};
use crate::theme::{
    self, aligned_row, centered_column, ease_out_quint, format_bytes, format_rate, format_uptime,
    ip_or_dots, lerp_color, paint_bolt_icon, paint_chevron, paint_dashboard_background,
    paint_eye_icon, paint_ping_badge, paint_provider_badge_at, paint_refresh_icon,
    paint_signal_bars,
    paint_shield_emblem_animated, ping_color, primary_action_button, subtle_arrow_button,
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

/// Renders the customizable obsidian hero canvas with World Map / Ambient / Topo background.
pub fn render_dashboard_hero(app: &mut RelayApp, ui: &mut Ui) {
    let available = ui.available_rect_before_wrap();
    let time = ui.input(|i| i.time);
    let accent = app.accent();

    let (status_label, target_status_color, is_connected, is_connecting) = match &app.connection {
        ConnectionState::Connected { .. } => ("Secured", accent, true, false),
        ConnectionState::Connecting { .. } => ("Connecting", ACCENT_CONNECTING, false, true),
        ConnectionState::Disconnected if app.finding_fastest => {
            ("Finding fastest", ACCENT_CONNECTING, false, true)
        }
        ConnectionState::Disconnected => ("Unsecured", ACCENT_UNSECURED, false, false),
    };
    let status_color = theme::smooth_color(
        ui.ctx(),
        egui::Id::new("hero_status_col"),
        target_status_color,
        0.24,
    );
    let emblem_accent = if is_connected { status_color } else { accent };

    let active_relay: Option<Relay> = match &app.connection {
        ConnectionState::Connected { relay, .. } | ConnectionState::Connecting { relay, .. } => {
            Some(relay.clone())
        }
        ConnectionState::Disconnected => app.selected_relay().cloned(),
    };

    let relay_coords = active_relay.as_ref().and_then(|r| r.effective_coords());

    let card_cfg = app.persisted.settings.tunnel_card.clone();
    let hide_ips = app.persisted.settings.hide_ips;

    // Cache last non-empty connecting stage & telemetry snapshot so collapsing reveals stay populated
    let stage_cache_id = egui::Id::new("dash_last_connecting_stage");
    if let ConnectionState::Connecting { stage, .. } = &app.connection {
        if !stage.is_empty() {
            ui.ctx()
                .data_mut(|d| d.insert_temp(stage_cache_id, stage.clone()));
        }
    }
    let display_stage: String = match &app.connection {
        ConnectionState::Connecting { stage, .. } if !stage.is_empty() => stage.clone(),
        ConnectionState::Disconnected if app.finding_fastest => {
            "Measuring lowest-ping server...".to_string()
        }
        _ => ui
            .ctx()
            .data(|d| d.get_temp::<String>(stage_cache_id))
            .unwrap_or_else(|| "Connecting...".to_string()),
    };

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
        } => {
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
        _ => ui
            .ctx()
            .data(|d| d.get_temp::<TelemetrySnapshot>(telemetry_cache_id)),
    };

    // Estimate hero content height so it centers cleanly at ANY window height
    let content_h: f32 = match &app.connection {
        ConnectionState::Connected { .. } => {
            if card_cfg.visible {
                let mut rows = 1.0_f32;
                if card_cfg.show_exit_ip || card_cfg.show_local_ip {
                    rows += 1.0;
                }
                if card_cfg.show_entry_ip {
                    rows += 1.0;
                }
                if card_cfg.show_speeds || card_cfg.show_totals {
                    rows += 1.3;
                }
                208.0 + rows * 25.0
            } else {
                200.0
            }
        }
        ConnectionState::Connecting { .. } => 252.0,
        ConnectionState::Disconnected if app.finding_fastest => 252.0,
        ConnectionState::Disconnected => {
            if active_relay.is_some() {
                200.0
            } else {
                184.0
            }
        }
    };
    let target_top_pad = ((available.height() - content_h) * 0.44).max(16.0);
    let top_pad = ui
        .ctx()
        .animate_value_with_time(egui::Id::new("hero_top_pad"), target_top_pad, 0.22);
    if (top_pad - target_top_pad).abs() > 0.25 {
        ui.ctx().request_repaint();
    }
    let col_w = (available.width() - 32.0).clamp(240.0, 420.0);

    // Exact content rect starting right at the medallion's top pixel so `shield_center` is
    // mathematically identical (0.0px drift) between background rings/glow and the 96x96 medallion.
    let content_rect = Rect::from_min_max(
        Pos2::new(available.left(), available.top() + top_pad),
        available.max,
    );
    let shield_center = Pos2::new(content_rect.center().x, content_rect.top() + 48.0);

    // Paint customizable obsidian background anchored directly on `shield_center`
    paint_dashboard_background(
        ui.painter(),
        available,
        shield_center,
        app.persisted.settings.background_style,
        emblem_accent,
        is_connected,
        relay_coords,
        time,
    );

    let mut toggle_hide_ips = false;
    let mut medallion_clicked = false;
    let mut open_locations = false;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // 1. Minimalist 96x96 focal toggle button — exact center matches `shield_center`
            let (shield_rect, shield_resp) =
                ui.allocate_exact_size(Vec2::new(96.0, 96.0), Sense::click());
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
                shield_rect.center(),
                status_color,
                emblem_accent,
                is_connected,
                is_connecting,
                hover_t,
                press_t,
                time,
            );
            let shield_tip = if is_connected {
                "Disconnect"
            } else if is_connecting {
                "Cancel"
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

            ui.add_space(14.0);

            // 2. Clean borderless status dot + 1-word status
            paint_centered_status_row(
                ui,
                status_label,
                status_color,
                is_connected || is_connecting,
                time,
            );

            ui.add_space(4.0);

            // 3. Bold Country + single crisp inline subtitle (`[MV] Düsseldorf · de-dus-wg-101`)
            if let Some(relay) = &active_relay {
                ui.label(
                    egui::RichText::new(&relay.country_name)
                        .size(28.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(6.0);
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
            } else if !app.persisted.has_any_account() {
                ui.label(
                    egui::RichText::new("Not signed in")
                        .size(24.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("Add Mullvad, PIA, or Proton to connect")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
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

            // 4a. Connecting stage pill (smooth reveal / collapse)
            theme::animated_reveal(
                ui,
                egui::Id::new("dash_connecting_stage"),
                is_connecting,
                0.20,
                |ui| {
                    ui.add_space(16.0);
                    egui::Frame::new()
                        .fill(with_alpha(BG_CARD, 232))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(egui::Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_width((col_w - 28.0).max(200.0));
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(&display_stage)
                                        .size(12.0)
                                        .color(TEXT_SECONDARY),
                                );
                            });
                        });
                },
            );

            // 4b. Connected telemetry card (smooth reveal / collapse + inline Hide IP eye button)
            let telemetry_open = is_connected && card_cfg.visible;
            theme::animated_reveal(
                ui,
                egui::Id::new("dash_telemetry_card"),
                telemetry_open,
                0.24,
                |ui| {
                    let Some(snap) = &display_telemetry else {
                        return;
                    };
                    ui.add_space(16.0);
                    egui::Frame::new()
                        .fill(with_alpha(BG_CARD, 230))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(11))
                        .inner_margin(egui::Margin::symmetric(13, 10))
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

                            // Row 1: Public Exit IP + Local Tunnel IP
                            if card_cfg.show_exit_ip || card_cfg.show_local_ip {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if card_cfg.show_exit_ip {
                                        ui.label(
                                            egui::RichText::new("Out")
                                                .size(11.0)
                                                .color(TEXT_DIM),
                                        );
                                        if let Some(pub_ip) = &snap.exit_ip {
                                            ip_or_dots(ui, pub_ip, hide_ips, 11.5, TEXT_PRIMARY);
                                        } else {
                                            ui.label(
                                                egui::RichText::new("Checking")
                                                    .size(11.0)
                                                    .color(TEXT_DIM),
                                            );
                                        }
                                    }

                                    if card_cfg.show_local_ip {
                                        if card_cfg.show_exit_ip {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ip_or_dots(
                                                        ui,
                                                        &snap.local_v4,
                                                        hide_ips,
                                                        11.0,
                                                        TEXT_SECONDARY,
                                                    );
                                                    ui.label(
                                                        egui::RichText::new("In")
                                                            .size(11.0)
                                                            .color(TEXT_DIM),
                                                    );
                                                },
                                            );
                                        } else {
                                            ui.label(
                                                egui::RichText::new("In")
                                                    .size(11.0)
                                                    .color(TEXT_DIM),
                                            );
                                            ip_or_dots(
                                                ui,
                                                &snap.local_v4,
                                                hide_ips,
                                                11.5,
                                                TEXT_PRIMARY,
                                            );
                                        }
                                    }
                                });
                            }

                            // Row 2: WireGuard Entry Gateway Endpoint
                            if card_cfg.show_entry_ip {
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("Entry")
                                            .size(10.5)
                                            .color(TEXT_DIM),
                                    );
                                    ip_or_dots(ui, &snap.endpoint, hide_ips, 10.5, TEXT_SECONDARY);

                                    if app.persisted.settings.split_tunnel_enabled {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new("Split")
                                                        .size(10.0)
                                                        .color(accent),
                                                );
                                            },
                                        );
                                    }
                                });
                            }

                            // Row 3: Live Speeds / Data Transferred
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

                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(rx_str)
                                            .size(11.0)
                                            .monospace()
                                            .color(TEXT_PRIMARY),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            egui::RichText::new(tx_str)
                                                .size(11.0)
                                                .monospace()
                                                .color(TEXT_SECONDARY),
                                        );
                                    });
                                });
                            }
                        });
                },
            );
        });
    });

    if toggle_hide_ips {
        app.persisted.settings.hide_ips = !app.persisted.settings.hide_ips;
        app.save_state();
    }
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
                if !app.persisted.has_any_account() {
                    app.navigate(Screen::Accounts);
                } else if let Some(relay) = active_relay {
                    if app.persisted.is_logged_in(relay.provider) {
                        app.connect_to_relay(relay);
                    } else {
                        app.navigate(Screen::Accounts);
                    }
                } else {
                    app.navigate(Screen::Locations);
                }
            }
        }
    }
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

        if !app.persisted.has_any_account() {
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                egui::RichText::new("No account")
                                    .size(12.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                egui::RichText::new("Add Mullvad, PIA, or Proton")
                                    .size(11.0)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if subtle_arrow_button(ui, "Sign in", 82.0).clicked() {
                                app.navigate(Screen::Accounts);
                            }
                        });
                    });
                });

            if primary_action_button(
                ui,
                "Add account",
                accent,
                theme::contrast_text_on(accent),
                true,
            )
            .clicked()
            {
                app.navigate(Screen::Accounts);
            }
            return;
        }

        // Location Selector Card + 1-click Fastest Auto-Connect button
        let selected = app.selected_relay().cloned();
        let selected_ping = selected.as_ref().and_then(|r| app.relay_ping_ms(r));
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
            if switch_location_button(ui, selected.as_ref(), selected_ping, loc_w).clicked() {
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

        if open_locations {
            app.navigate(Screen::Locations);
        } else if trigger_fastest {
            if app.finding_fastest {
                app.disconnect();
            } else {
                app.connect_fastest(ProviderFilter::All);
            }
        }

        // Primary Action Row (smoothly cross-fades colors & slides Reconnect button in/out)
        let is_connected = matches!(&app.connection, ConnectionState::Connected { .. });
        let is_connecting =
            matches!(&app.connection, ConnectionState::Connecting { .. }) || app.finding_fastest;
        let can_connect = selected
            .as_ref()
            .map(|r| app.persisted.is_logged_in(r.provider))
            .unwrap_or(false);

        let (label, target_base, target_hover, target_press, target_fg) = if is_connected {
            (
                "Disconnect",
                Color32::from_rgb(172, 54, 54),
                Color32::from_rgb(202, 68, 68),
                Color32::from_rgb(148, 44, 44),
                Color32::WHITE,
            )
        } else if is_connecting {
            (
                "Cancel",
                Color32::from_rgb(54, 28, 30),
                Color32::from_rgb(68, 34, 38),
                Color32::from_rgb(44, 22, 24),
                ACCENT_UNSECURED,
            )
        } else if can_connect {
            (
                "Connect",
                accent,
                lerp_color(accent, Color32::WHITE, 0.10),
                lerp_color(accent, Color32::BLACK, 0.14),
                theme::contrast_text_on(accent),
            )
        } else {
            (
                "Select location",
                BG_CARD_ALT,
                BG_HOVER,
                Color32::from_rgb(36, 41, 56),
                TEXT_PRIMARY,
            )
        };

        let cur_base = theme::smooth_color(
            ui.ctx(),
            egui::Id::new("dock_action_base"),
            target_base,
            0.22,
        );
        let cur_hover = theme::smooth_color(
            ui.ctx(),
            egui::Id::new("dock_action_hover"),
            target_hover,
            0.22,
        );
        let cur_press = theme::smooth_color(
            ui.ctx(),
            egui::Id::new("dock_action_press"),
            target_press,
            0.22,
        );
        let cur_fg = theme::smooth_color(
            ui.ctx(),
            egui::Id::new("dock_action_fg"),
            target_fg,
            0.22,
        );

        let raw_rec_t = ui.ctx().animate_bool_with_time(
            egui::Id::new("dock_reconnect_t"),
            is_connected,
            0.22,
        );
        let rec_t = ease_out_quint(raw_rec_t);
        if raw_rec_t > 0.002 && raw_rec_t < 0.998 {
            ui.ctx().request_repaint();
        }

        let mut primary_clicked = false;
        let mut reconnect_clicked = false;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let total_w = ui.available_width();
            let show_rec = raw_rec_t > 0.004;
            let gap_w = if show_rec { 8.0 * rec_t } else { 0.0 };
            let rec_w = if show_rec {
                (44.0 * rec_t).max(1.0)
            } else {
                0.0
            };
            let main_w = (total_w - gap_w - rec_w).max(120.0);

            let (rect, resp) = ui.allocate_exact_size(Vec2::new(main_w, 44.0), Sense::click());
            if ui.is_rect_visible(rect) {
                let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                    resp.id.with("h"),
                    resp.hovered(),
                    0.14,
                ));
                let down = resp.is_pointer_button_down_on();
                let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                    resp.id.with("p"),
                    down,
                    if down { 0.06 } else { 0.14 },
                ));
                let bg = lerp_color(lerp_color(cur_base, cur_hover, hover_t), cur_press, press_t);
                let draw_rect = Rect::from_center_size(
                    rect.center(),
                    rect.size() * (1.0 - 0.025 * press_t),
                );
                ui.painter()
                    .rect_filled(draw_rect, CornerRadius::same(10), bg);
                ui.painter().text(
                    draw_rect.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::new(14.5, FontFamily::Proportional),
                    cur_fg,
                );
            }
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                primary_clicked = true;
            }

            if show_rec {
                if gap_w > 0.0 {
                    ui.add_space(gap_w);
                }
                let (r_rect, r_resp) = ui.allocate_exact_size(
                    Vec2::new(rec_w, 44.0),
                    if is_connected {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                if ui.is_rect_visible(r_rect) {
                    let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                        r_resp.id.with("h"),
                        is_connected && r_resp.hovered(),
                        0.14,
                    ));
                    let down = is_connected && r_resp.is_pointer_button_down_on();
                    let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                        r_resp.id.with("p"),
                        down,
                        if down { 0.06 } else { 0.14 },
                    ));
                    let bg_raw = lerp_color(
                        lerp_color(BG_CARD_ALT, BG_HOVER, hover_t),
                        Color32::from_rgb(36, 41, 56),
                        press_t,
                    );
                    let border_raw = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);
                    let alpha_u8 = |c: Color32| -> Color32 {
                        with_alpha(c, ((c.a() as f32) * rec_t).round().clamp(0.0, 255.0) as u8)
                    };
                    let draw_rect = Rect::from_center_size(
                        r_rect.center(),
                        r_rect.size() * (1.0 - 0.03 * press_t),
                    );
                    let clipped = ui.painter().with_clip_rect(r_rect.intersect(ui.clip_rect()));
                    clipped.rect(
                        draw_rect,
                        CornerRadius::same(10),
                        alpha_u8(bg_raw),
                        Stroke::new(1.0_f32, alpha_u8(border_raw)),
                        StrokeKind::Inside,
                    );
                    paint_refresh_icon(
                        &clipped,
                        draw_rect.center(),
                        7.2 * (1.0 - 0.03 * press_t),
                        hover_t * 0.65,
                        alpha_u8(TEXT_PRIMARY),
                    );
                }
                if is_connected
                    && r_resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Reconnect")
                        .clicked()
                {
                    reconnect_clicked = true;
                }
            }
        });

        if primary_clicked {
            if is_connected || is_connecting {
                app.disconnect();
            } else if let Some(relay) = selected {
                if app.persisted.is_logged_in(relay.provider) {
                    app.connect_to_relay(relay);
                } else {
                    app.navigate(Screen::Accounts);
                }
            } else {
                app.navigate(Screen::Locations);
            }
        } else if reconnect_clicked {
            if let Some(relay) = selected {
                app.connect_to_relay(relay);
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
    let galley = ui
        .painter()
        .layout_no_wrap(subtitle, font.clone(), TEXT_SECONDARY);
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

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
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
        if let Some(ms) = ping_ms {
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

        let pulse = if finding {
            ui.ctx().request_repaint();
            let t = ui.input(|i| i.time);
            0.55 + 0.45 * ((t * 5.0).sin() as f32 * 0.5 + 0.5)
        } else {
            1.0
        };

        let bolt_col = if finding {
            with_alpha(ACCENT_CONNECTING, (pulse * 255.0) as u8)
        } else {
            lerp_color(accent, TEXT_PRIMARY, hover_t * 0.35)
        };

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

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if finding {
            "Cancel fastest server search"
        } else {
            "Auto-connect to lowest-ping server"
        })
}
