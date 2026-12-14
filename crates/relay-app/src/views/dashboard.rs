use crate::app::{ConnectionState, RelayApp, Screen};
use crate::theme::{
    self, centered_column, ease_out_quint, format_bytes, format_rate, format_uptime, ip_or_dots,
    lerp_color, paint_chevron, paint_dashboard_background, paint_eye_icon,
    paint_provider_badge_at, paint_refresh_icon, paint_shield_emblem_animated,
    primary_action_button, subtle_arrow_button, with_alpha, ACCENT_CONNECTING, ACCENT_UNSECURED,
    BG_CARD, BG_CARD_ALT, BG_HOVER, BORDER_STRONG, BORDER_SUBTLE, TEXT_DIM, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use relay_core::{Provider, Relay};

/// Renders the customizable obsidian hero canvas with World Map / Ambient / Topo background.
pub fn render_dashboard_hero(app: &mut RelayApp, ui: &mut Ui) {
    let available = ui.available_rect_before_wrap();
    let time = ui.input(|i| i.time);
    let accent = app.accent();

    let (status_label, status_color, is_connected, is_connecting) = match &app.connection {
        ConnectionState::Connected { .. } => ("Secured connection", accent, true, false),
        ConnectionState::Connecting { .. } => ("Connecting", ACCENT_CONNECTING, false, true),
        ConnectionState::Disconnected => ("Unsecured connection", ACCENT_UNSECURED, false, false),
    };

    let active_relay: Option<Relay> = match &app.connection {
        ConnectionState::Connected { relay, .. } | ConnectionState::Connecting { relay, .. } => {
            Some(relay.clone())
        }
        ConnectionState::Disconnected => app.selected_relay().cloned(),
    };

    let relay_coords = active_relay.as_ref().and_then(|r| r.effective_coords());

    let card_cfg = app.persisted.settings.tunnel_card.clone();
    let hide_ips = app.persisted.settings.hide_ips;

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
                238.0 + rows * 25.0
            } else {
                232.0
            }
        }
        ConnectionState::Connecting { .. } => 278.0,
        ConnectionState::Disconnected => {
            if active_relay.is_some() {
                232.0
            } else {
                210.0
            }
        }
    };
    let top_pad = ((available.height() - content_h) * 0.44).max(16.0);
    let col_w = (available.width() - 32.0).clamp(240.0, 420.0);

    // Exact content rect starting right at the medallion's top pixel so `shield_center` is
    // mathematically identical (0.0px drift) between background rings/glow and the medallion.
    let content_rect = Rect::from_min_max(
        Pos2::new(available.left(), available.top() + top_pad),
        available.max,
    );
    let shield_center = Pos2::new(content_rect.center().x, content_rect.top() + 52.0);

    // Paint customizable obsidian background anchored directly on `shield_center`
    paint_dashboard_background(
        ui.painter(),
        available,
        shield_center,
        app.persisted.settings.background_style,
        accent,
        is_connected,
        relay_coords,
        time,
    );

    let mut toggle_hide_ips = false;
    let mut medallion_clicked = false;
    let mut open_locations = false;

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(content_rect), |ui| {
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            // 1. Interactive machined obsidian medallion — exact center matches `shield_center`
            let (shield_rect, shield_resp) =
                ui.allocate_exact_size(Vec2::new(104.0, 104.0), Sense::click());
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
                accent,
                is_connected,
                is_connecting,
                hover_t,
                press_t,
                time,
            );
            let shield_tip = if is_connected {
                "Click to disconnect"
            } else if is_connecting {
                "Click to cancel"
            } else {
                "Click to secure connection"
            };
            if shield_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(shield_tip)
                .clicked()
            {
                medallion_clicked = true;
            }

            ui.add_space(14.0);

            // 2. Frosted status capsule pill
            paint_centered_status_row(
                ui,
                status_label,
                status_color,
                is_connected || is_connecting,
                time,
            );

            ui.add_space(14.0);

            // 3. Location title + tight city lockup + interactive server metadata pill
            if let Some(relay) = &active_relay {
                ui.label(
                    egui::RichText::new(&relay.country_name)
                        .size(30.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                if !relay.city.is_empty() && !relay.city.eq_ignore_ascii_case(&relay.country_name) {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(&relay.city)
                            .size(14.5)
                            .color(TEXT_SECONDARY),
                    );
                }

                ui.add_space(10.0);
                if paint_centered_provider_host(ui, relay.provider, &relay.display_label) {
                    open_locations = true;
                }
            } else if !app.persisted.has_any_account() {
                ui.label(
                    egui::RichText::new("Ready to connect")
                        .size(22.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(3.0);
                ui.label(
                    egui::RichText::new("Sign in to Mullvad or PIA to unlock servers")
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
            } else {
                ui.label(
                    egui::RichText::new(if app.relays_loading {
                        "Loading servers..."
                    } else {
                        "Select a location"
                    })
                    .size(21.0)
                    .strong()
                    .color(TEXT_PRIMARY),
                );
            }

            // 4. Connection telemetry card (customizable fields + inline Hide IP eye button)
            match &app.connection {
                ConnectionState::Connecting { stage, .. } => {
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
                                    egui::RichText::new(stage)
                                        .size(12.0)
                                        .color(TEXT_SECONDARY),
                                );
                            });
                        });
                }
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
                } if card_cfg.visible => {
                    ui.add_space(16.0);
                    egui::Frame::new()
                        .fill(with_alpha(BG_CARD, 230))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(11))
                        .inner_margin(egui::Margin::symmetric(13, 10))
                        .show(ui, |ui| {
                            ui.set_width((col_w - 26.0).max(220.0));

                            // Card Header: Tunnel  [Eye toggle]   [Handshake OK · 01:18]
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Tunnel")
                                        .size(11.5)
                                        .strong()
                                        .color(TEXT_SECONDARY),
                                );

                                let (eye_rect, eye_resp) =
                                    ui.allocate_exact_size(Vec2::new(22.0, 18.0), Sense::click());
                                if ui.is_rect_visible(eye_rect) {
                                    let h = ui.ctx().animate_bool_with_time(
                                        eye_resp.id.with("h"),
                                        eye_resp.hovered(),
                                        0.12,
                                    );
                                    if h > 0.01 {
                                        ui.painter().rect_filled(
                                            eye_rect,
                                            CornerRadius::same(5),
                                            with_alpha(TEXT_SECONDARY, (h * 28.0) as u8),
                                        );
                                    }
                                    paint_eye_icon(
                                        ui.painter(),
                                        eye_rect.center(),
                                        5.5,
                                        hide_ips,
                                        lerp_color(
                                            if hide_ips { accent } else { TEXT_DIM },
                                            TEXT_PRIMARY,
                                            h,
                                        ),
                                    );
                                }
                                if eye_resp
                                    .on_hover_text(if hide_ips {
                                        "Show IP addresses"
                                    } else {
                                        "Hide IP addresses"
                                    })
                                    .clicked()
                                {
                                    toggle_hide_ips = true;
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if card_cfg.show_uptime {
                                        let uptime = format_uptime(connected_at.elapsed().as_secs());
                                        ui.label(
                                            egui::RichText::new(uptime)
                                                .size(11.0)
                                                .monospace()
                                                .color(accent),
                                        );
                                    }
                                    if card_cfg.show_handshake && *last_handshake_epoch_secs > 0 {
                                        let lbl = if card_cfg.show_uptime {
                                            "Handshake OK ·"
                                        } else {
                                            "Handshake OK"
                                        };
                                        ui.label(
                                            egui::RichText::new(lbl).size(10.0).color(TEXT_DIM),
                                        );
                                    }
                                });
                            });

                            // Row 1: Public Exit IP (what websites see) + Local Tunnel IP
                            if card_cfg.show_exit_ip || card_cfg.show_local_ip {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if card_cfg.show_exit_ip {
                                        ui.label(
                                            egui::RichText::new("Out")
                                                .size(11.0)
                                                .color(TEXT_DIM),
                                        );
                                        if let Some(pub_ip) = exit_ip {
                                            ip_or_dots(ui, pub_ip, hide_ips, 11.5, TEXT_PRIMARY);
                                        } else {
                                            ui.label(
                                                egui::RichText::new("Checking...")
                                                    .size(11.0)
                                                    .color(TEXT_DIM),
                                            );
                                        }
                                    }

                                    if card_cfg.show_local_ip {
                                        let local_v4 = config
                                            .address_v4
                                            .split('/')
                                            .next()
                                            .unwrap_or(&config.address_v4);
                                        if card_cfg.show_exit_ip {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ip_or_dots(
                                                        ui,
                                                        local_v4,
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
                                            ip_or_dots(ui, local_v4, hide_ips, 11.5, TEXT_PRIMARY);
                                        }
                                    }
                                });
                            }

                            // Row 2: WireGuard Entry Gateway Endpoint (distinct from Exit IP!)
                            if card_cfg.show_entry_ip {
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("Entry")
                                            .size(10.5)
                                            .color(TEXT_DIM),
                                    );
                                    let ep = format!(
                                        "{}:{}",
                                        config.endpoint_ip, config.endpoint_port
                                    );
                                    ip_or_dots(ui, &ep, hide_ips, 10.5, TEXT_SECONDARY);

                                    if app.persisted.settings.split_tunnel_enabled {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new("Split active")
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
                                        format_rate(*rx_rate_bps),
                                        format_bytes(*rx_bytes)
                                    ),
                                    (true, false) => format!("RX {}", format_rate(*rx_rate_bps)),
                                    (false, true) => format!("RX {}", format_bytes(*rx_bytes)),
                                    (false, false) => String::new(),
                                };
                                let tx_str = match (card_cfg.show_speeds, card_cfg.show_totals) {
                                    (true, true) => format!(
                                        "TX {} ({})",
                                        format_rate(*tx_rate_bps),
                                        format_bytes(*tx_bytes)
                                    ),
                                    (true, false) => format!("TX {}", format_rate(*tx_rate_bps)),
                                    (false, true) => format!("TX {}", format_bytes(*tx_bytes)),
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
                }
                ConnectionState::Connected { .. } => {}
                ConnectionState::Disconnected => {}
            }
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
                                egui::RichText::new("No VPN accounts signed in")
                                    .size(12.5)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                egui::RichText::new("Add Mullvad, PIA, or both")
                                    .size(11.0)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if subtle_arrow_button(ui, "Sign in", 86.0).clicked() {
                                app.navigate(Screen::Accounts);
                            }
                        });
                    });
                });

            if primary_action_button(
                ui,
                "Add VPN account",
                accent,
                Color32::from_rgb(8, 12, 14),
                true,
            )
            .clicked()
            {
                app.navigate(Screen::Accounts);
            }
            return;
        }

        // Switch Location Selector Card
        let selected = app.selected_relay().cloned();
        if switch_location_button(ui, selected.as_ref()).clicked() {
            app.navigate(Screen::Locations);
        }

        // Primary Action Row
        match &app.connection {
            ConnectionState::Disconnected => {
                let can_connect = selected
                    .as_ref()
                    .map(|r| app.persisted.is_logged_in(r.provider))
                    .unwrap_or(false);

                let label = if can_connect {
                    "Secure my connection"
                } else {
                    "Select a location"
                };

                let btn_bg = if can_connect { accent } else { BG_CARD_ALT };
                let btn_fg = if can_connect {
                    Color32::from_rgb(8, 12, 12)
                } else {
                    TEXT_PRIMARY
                };

                if primary_action_button(ui, label, btn_bg, btn_fg, true).clicked() {
                    if let Some(relay) = selected {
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
            ConnectionState::Connecting { .. } => {
                if primary_action_button(
                    ui,
                    "Cancel",
                    Color32::from_rgb(54, 28, 30),
                    ACCENT_UNSECURED,
                    true,
                )
                .clicked()
                {
                    app.disconnect();
                }
            }
            ConnectionState::Connected { .. } => {
                ui.horizontal(|ui| {
                    let gap = 8.0;
                    let reconnect_w = 44.0;
                    let disconnect_w = (ui.available_width() - reconnect_w - gap).max(120.0);

                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::new(disconnect_w, 44.0), Sense::click());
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
                        let bg = lerp_color(
                            Color32::from_rgb(172, 54, 54),
                            Color32::from_rgb(202, 68, 68),
                            hover_t,
                        );
                        let draw_rect = Rect::from_center_size(
                            rect.center(),
                            rect.size() * (1.0 - 0.025 * press_t),
                        );
                        ui.painter()
                            .rect_filled(draw_rect, CornerRadius::same(10), bg);
                        ui.painter().text(
                            draw_rect.center(),
                            Align2::CENTER_CENTER,
                            "Disconnect",
                            FontId::new(14.5, FontFamily::Proportional),
                            Color32::WHITE,
                        );
                    }
                    if resp.clicked() {
                        app.disconnect();
                    }

                    // Clean animated reconnect button with geometric refresh icon
                    let (r_rect, r_resp) =
                        ui.allocate_exact_size(Vec2::new(reconnect_w, 44.0), Sense::click());
                    if ui.is_rect_visible(r_rect) {
                        let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                            r_resp.id.with("h"),
                            r_resp.hovered(),
                            0.14,
                        ));
                        let down = r_resp.is_pointer_button_down_on();
                        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                            r_resp.id.with("p"),
                            down,
                            if down { 0.06 } else { 0.14 },
                        ));
                        let bg = lerp_color(BG_CARD_ALT, BG_HOVER, hover_t);
                        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);
                        let draw_rect = Rect::from_center_size(
                            r_rect.center(),
                            r_rect.size() * (1.0 - 0.03 * press_t),
                        );
                        ui.painter().rect(
                            draw_rect,
                            CornerRadius::same(10),
                            bg,
                            Stroke::new(1.0_f32, border),
                            StrokeKind::Inside,
                        );
                        paint_refresh_icon(
                            ui.painter(),
                            draw_rect.center(),
                            7.2,
                            hover_t * 0.65,
                            TEXT_PRIMARY,
                        );
                    }
                    if r_resp.on_hover_text("Reconnect / Refresh tunnel").clicked() {
                        if let Some(relay) = selected {
                            app.connect_to_relay(relay);
                        }
                    }
                });
            }
        }
    });
}

fn paint_centered_status_row(
    ui: &mut Ui,
    label: &str,
    color: Color32,
    live_pulse: bool,
    time: f64,
) {
    let font = FontId::new(11.5, FontFamily::Proportional);
    let text_col = lerp_color(TEXT_PRIMARY, color, 0.72);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, text_col);
    let dot_d = 6.0;
    let gap = 7.5;
    let pad_l = 10.5;
    let pad_r = 12.0;
    let total_w = pad_l + dot_d + gap + galley.size().x + pad_r;
    let row_h = 24.0;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let pill_bg = with_alpha(lerp_color(BG_CARD, color, 0.08), 228);
        let pill_border = with_alpha(color, if live_pulse { 82 } else { 58 });
        ui.painter().rect(
            rect,
            CornerRadius::same(12),
            pill_bg,
            Stroke::new(1.0_f32, pill_border),
            StrokeKind::Inside,
        );

        let dot_center = Pos2::new(rect.left() + pad_l + dot_d * 0.5, rect.center().y);
        let halo_r = if live_pulse {
            let p = ((time * 2.2).sin() as f32) * 0.5 + 0.5;
            4.8 + p * 1.4
        } else {
            4.8
        };
        ui.painter()
            .circle_filled(dot_center, halo_r, with_alpha(color, 44));
        ui.painter().circle_filled(dot_center, dot_d * 0.5, color);

        let text_pos = Pos2::new(
            rect.left() + pad_l + dot_d + gap,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, text_col);
    }
}

/// Interactive frosted server metadata capsule (`[PIA] | de_berlin #1 >`).
/// Returns `true` when clicked to jump straight to Locations.
fn paint_centered_provider_host(ui: &mut Ui, provider: Provider, host: &str) -> bool {
    let font = FontId::new(11.5, FontFamily::Monospace);
    let galley = ui
        .painter()
        .layout_no_wrap(host.to_string(), font, TEXT_SECONDARY);
    let badge_w = if provider.short_tag().len() <= 2 {
        26.0
    } else {
        30.0
    };
    let badge_h: f32 = 17.0;
    let pad_l = 6.0;
    let div_gap = 8.0;
    let chev_w = 10.0;
    let pad_r = 9.0;
    let total_w = pad_l + badge_w + div_gap + 1.0 + div_gap + galley.size().x + 6.0 + chev_w + pad_r;
    let row_h = 28.0;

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
            Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.024 * press_t));
        let bg = with_alpha(lerp_color(BG_CARD, BG_HOVER, hover_t), 216);
        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(9),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let (fg, pbg) = theme::provider_colors(provider);
        let badge_rect = Rect::from_center_size(
            Pos2::new(draw_rect.left() + pad_l + badge_w * 0.5, draw_rect.center().y),
            Vec2::new(badge_w, badge_h),
        );
        paint_provider_badge_at(ui.painter(), badge_rect, provider, fg, pbg);

        let div_x = badge_rect.right() + div_gap;
        ui.painter().line_segment(
            [
                Pos2::new(div_x, draw_rect.center().y - 6.0),
                Pos2::new(div_x, draw_rect.center().y + 6.0),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
        );

        let text_col = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t * 0.75);
        let text_pos = Pos2::new(
            div_x + 1.0 + div_gap,
            draw_rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, text_col);

        let chev_center = Pos2::new(
            draw_rect.right() - pad_r - chev_w * 0.35 + hover_t * 1.6,
            draw_rect.center().y,
        );
        paint_chevron(
            ui.painter(),
            chev_center,
            3.6,
            0.0,
            lerp_color(TEXT_DIM, TEXT_PRIMARY, hover_t),
        );
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Change server location")
        .clicked()
}

fn switch_location_button(ui: &mut Ui, selected: Option<&Relay>) -> egui::Response {
    let desired = Vec2::new(ui.available_width(), 50.0);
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
        let bg = lerp_color(BG_CARD, BG_HOVER, hover_t);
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

        let left_x = draw_rect.left() + 14.0;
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

            ui.painter().text(
                Pos2::new(pill.right() + 10.0, draw_rect.center().y - 7.5),
                Align2::LEFT_CENTER,
                "Switch location",
                FontId::new(10.5, FontFamily::Proportional),
                TEXT_DIM,
            );
            ui.painter().text(
                Pos2::new(pill.right() + 10.0, draw_rect.center().y + 7.5),
                Align2::LEFT_CENTER,
                relay.location_title(),
                FontId::new(13.0, FontFamily::Proportional),
                TEXT_PRIMARY,
            );
        } else {
            ui.painter().text(
                Pos2::new(left_x, draw_rect.center().y),
                Align2::LEFT_CENTER,
                "Switch location",
                FontId::new(13.5, FontFamily::Proportional),
                TEXT_PRIMARY,
            );
        }

        paint_chevron(
            ui.painter(),
            Pos2::new(draw_rect.right() - 16.0 + hover_t * 2.0, draw_rect.center().y),
            5.0,
            0.0,
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
        );
    }

    resp
}
