use crate::app::{ConnectionState, RelayApp, Screen};
use crate::theme::{
    self, aligned_row, centered_column, ease_out_quint, format_bytes, format_rate, format_uptime,
    ip_or_dots, lerp_color, paint_bolt_icon, paint_chevron,
    paint_eye_icon, paint_ping_badge, paint_provider_badge_at, paint_refresh_icon,
    paint_shield_emblem_animated, ping_color, primary_action_button,
    truncate_with_ellipsis, with_alpha, ACCENT_CONNECTING, ACCENT_UNSECURED, BG_CARD, BG_CARD_ALT,
    BG_HOVER, BORDER_STRONG, BORDER_SUBTLE, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use relay_core::{ProviderFilter, Relay, TunnelCardConfig};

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
    pub compact: bool,
}

const HEADER_HEIGHT: f32 = 26.0;
const ADDRESS_HEIGHT: f32 = 24.0;

fn traffic_height(card: &TunnelCardConfig) -> f32 {
    match (card.show_speeds, card.show_totals) {
        (true, true) => 56.0,
        (false, false) => 0.0,
        _ => 38.0,
    }
}

pub(super) fn hero_layout(height: f32, telemetry_t: f32, card: &TunnelCardConfig) -> HeroLayout {
    let compact = height < 380.0;
    let rows = u8::from(card.show_exit_ip)
        + u8::from(card.show_local_ip)
        + u8::from(card.show_entry_ip);
    let padding = if compact { 18.0 } else { 26.0 };
    let card_h = padding + HEADER_HEIGHT + f32::from(rows) * ADDRESS_HEIGHT
        + traffic_height(card) + if rows > 0 { 5.0 } else { 0.0 };
    let diameter = if compact { egui::lerp(104.0..=64.0, telemetry_t) } else { 104.0 };
    let gap = if compact { 8.0 } else { 16.0 };
    let top_pad = ((height - diameter - (card_h + gap) * telemetry_t) * 0.5).max(0.0);
    HeroLayout { top_pad, diameter, compact }
}

/// Renders the customizable obsidian hero canvas with World Map / Ambient / Topo background.
pub fn render_dashboard_hero(app: &mut RelayApp, ui: &mut Ui, surface: Color32) {
    let available = ui.available_rect_before_wrap();
    let reduced = app.persisted.settings.reduce_motion;
    let time = if reduced { 0.0 } else { ui.input(|i| i.time) };
    let accent = app.accent();

    let is_connected = matches!(app.connection, ConnectionState::Connected { .. });
    let is_connecting = matches!(app.connection, ConnectionState::Connecting { .. }) || app.finding_fastest;
    let target_status_color = if is_connected {
        accent
    } else if is_connecting {
        ACCENT_CONNECTING
    } else {
        ACCENT_UNSECURED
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
    let HeroLayout { top_pad, diameter, compact } =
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
    );

    let mut toggle_hide_ips = false;
    let mut medallion_clicked = false;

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
                    let split = card_cfg.show_split_status && app.persisted.settings.split_tunnel_enabled;
                    egui::Frame::new()
                        .fill(with_alpha(BG_CARD, 232))
                        .stroke(Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, accent, 0.10)))
                        .corner_radius(14)
                        .inner_margin(egui::Margin::symmetric(14, if compact { 8 } else { 12 }))
                        .show(ui, |ui| {
                            ui.set_width(col_w - 30.0);
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            let addresses = card_cfg.show_exit_ip || card_cfg.show_local_ip || card_cfg.show_entry_ip;
                            aligned_row(ui, ui.available_width(), HEADER_HEIGHT, |ui| {
                                if card_cfg.show_handshake {
                                    handshake_indicator(ui, snap.last_handshake_epoch_secs, snap.uptime_secs, accent);
                                }
                                ui.label(egui::RichText::new("Tunnel").strong().size(14.0).color(TEXT_PRIMARY));
                                if split {
                                    egui::Frame::new()
                                        .fill(accent.gamma_multiply(0.13))
                                        .corner_radius(5)
                                        .inner_margin(egui::Margin::symmetric(6, 3))
                                        .show(ui, |ui| {
                                            ui.label(egui::RichText::new("Split tunneling on").size(10.5).color(accent));
                                        });
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if addresses {
                                        toggle_hide_ips = privacy_button(ui, hide_ips, telemetry_open, accent);
                                    }
                                    if card_cfg.show_uptime {
                                        ui.label(egui::RichText::new(format_uptime(snap.uptime_secs))
                                            .size(12.0).monospace().color(TEXT_SECONDARY))
                                            .on_hover_text("Connected for");
                                    }
                                });
                            });
                            if addresses {
                                ui.add_space(5.0);
                            }
                            if card_cfg.show_exit_ip {
                                address_row(
                                    ui, "Exit IP", "Public IP seen by sites reached through the VPN",
                                    snap.exit_ip.as_deref(), hide_ips,
                                );
                            }
                            if card_cfg.show_local_ip {
                                address_row(
                                    ui, "Tunnel IP", "Private address assigned to this device inside the VPN",
                                    Some(&snap.local_v4), hide_ips,
                                );
                            }
                            if card_cfg.show_entry_ip {
                                address_row(
                                    ui, "VPN server", "WireGuard server address and port",
                                    Some(&snap.endpoint), hide_ips,
                                );
                            }
                            if card_cfg.show_speeds || card_cfg.show_totals {
                                traffic_footer(ui, snap, card_cfg, accent);
                            }
                        });
                },
            );
        });
    });

    if medallion_clicked {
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

fn handshake_indicator(ui: &mut Ui, timestamp: u64, uptime_secs: u64, accent: Color32) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(10.0, HEADER_HEIGHT), Sense::hover());
    let now_epoch = chrono::Utc::now().timestamp().max(0) as u64;
    let age = if timestamp == 0 {
        None
    } else {
        Some(now_epoch.saturating_sub(timestamp))
    };
    let color = match age {
        None if uptime_secs >= 10 => ACCENT_UNSECURED,
        None if uptime_secs >= 5 => ACCENT_CONNECTING,
        None => TEXT_DIM,
        Some(a) if a >= 195 => ACCENT_UNSECURED,
        Some(a) if a >= 155 => ACCENT_CONNECTING,
        Some(_) => accent,
    };
    ui.painter().circle_filled(rect.center(), 5.0, color.gamma_multiply(0.16));
    ui.painter().circle_filled(rect.center(), 3.0, color);
    response.on_hover_ui(|ui| match age {
        None if uptime_secs >= 10 => {
            ui.label("No WireGuard handshake reply yet — checking tunnel");
        }
        None => {
            ui.label("Waiting for WireGuard handshake");
        }
        Some(a) if a >= 195 => {
            ui.label(format!("WireGuard handshake expired ({a}s ago) — tunnel stalled"));
        }
        Some(a) if a >= 155 => {
            ui.label(format!("WireGuard handshake overdue ({a}s ago) — rekeying"));
        }
        Some(a) => {
            ui.label(format!("Last WireGuard handshake: {a}s ago"));
        }
    });
}

fn privacy_button(ui: &mut Ui, hidden: bool, enabled: bool, accent: Color32) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(HEADER_HEIGHT), sense);
    let hover = ui.ctx().animate_bool(response.id, enabled && response.hovered());
    let scale = if response.is_pointer_button_down_on() { 0.92 } else { 1.0 };
    let color = if hidden { accent } else { TEXT_SECONDARY };
    ui.painter().rect_filled(rect, 7, color.gamma_multiply(0.08 + 0.09 * hover));
    paint_eye_icon(ui.painter(), rect.center(), 6.5 * scale, hidden, lerp_color(color, TEXT_PRIMARY, hover));
    theme::focus_ring(ui, &response);
    enabled && response.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if hidden { "Show IPs" } else { "Hide IPs" })
        .clicked()
}

fn traffic_footer(ui: &mut Ui, snap: &TelemetrySnapshot, card: &TunnelCardConfig, accent: Color32) {
    let size = Vec2::new(ui.available_width(), traffic_height(card));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let line = Stroke::new(1.0_f32, BORDER_SUBTLE);
    let top = rect.top() + 8.0;
    painter.hline(rect.x_range(), top, line);
    painter.vline(rect.center().x, top + 10.0..=rect.bottom() - 2.0, line);

    for (x, direction, rate, total, label) in [
        (rect.left(), 1.0, snap.rx_rate_bps, snap.rx_bytes, "received"),
        (rect.center().x + 14.0, -1.0, snap.tx_rate_bps, snap.tx_bytes, "sent"),
    ] {
        let center = Pos2::new(x + 6.0, top + 19.0);
        let arrow = Stroke::new(1.6_f32, accent);
        let stem = Vec2::new(0.0, 5.5 * direction);
        let tip = center + stem;
        painter.line_segment([center - stem, tip], arrow);
        for dx in [-4.5, 4.5] {
            painter.line_segment([tip, tip + Vec2::new(dx, -4.5 * direction)], arrow);
        }
        let value = if card.show_speeds { format_rate(rate) } else { format_bytes(total) };
        let text = center + Vec2::new(13.0, 0.0);
        painter.text(text, Align2::LEFT_CENTER, value, FontId::monospace(13.0), TEXT_PRIMARY);
        if card.show_speeds && card.show_totals {
            painter.text(
                text + Vec2::new(0.0, 18.0),
                Align2::LEFT_CENTER,
                format!("{} {label}", format_bytes(total)),
                FontId::proportional(11.5),
                TEXT_SECONDARY,
            );
        }
    }
}

fn address_row(ui: &mut Ui, label: &str, hint: &str, address: Option<&str>, hidden: bool) {
    aligned_row(ui, ui.available_width(), ADDRESS_HEIGHT, |ui| {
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
    let accent = app.accent();

    let max_dock_w = (ui.available_width() - 32.0).clamp(240.0, 440.0);

    centered_column(ui, max_dock_w, 14.0, 16.0, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 10.0);

        // Location selector and fastest server (always reflect the active tunnel if connected)
        let selected = app.active_or_selected_relay();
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
        } else if reconnect_clicked {
            app.reconnect_current();
        } else if primary_clicked && (is_connected || is_connecting) {
            app.disconnect();
        } else if primary_clicked {
            if let Some(relay) = selected {
                app.connect_to_relay(relay.clone());
            } else {
                app.navigate(Screen::Locations);
            }
        }
    });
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
