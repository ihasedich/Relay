use crate::app::{MultiVpnApp, Screen};
use crate::theme::{
    self, add_centered_singleline, back_button, card_frame, lerp_color, primary_action_button,
    subtle_arrow_button, subtle_button, toggle_switch_colored, with_alpha, ACCENT_SECURED,
    ACCENT_UNSECURED, BG_CARD_ALT, BG_HOVER, BG_INPUT, BORDER_STRONG, BORDER_SUBTLE, TEXT_DIM,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use multivpn_core::{AccentTheme, BackgroundStyle, DnsMode};

pub fn render_settings(app: &mut MultiVpnApp, ui: &mut Ui) {
    let mut changed = false;
    let mut split_changed = false;

    let avail_w = ui.available_width();
    let content_w = (avail_w - 28.0).clamp(260.0, 520.0);
    let side_pad = ((avail_w - content_w) * 0.5).max(14.0);
    let accent = app.accent();

    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: side_pad as i8,
            right: side_pad as i8,
            top: 10,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.set_width(content_w);

            ui.horizontal(|ui| {
                if back_button(ui).clicked() {
                    app.navigate(Screen::Dashboard);
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Settings")
                        .size(15.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
            });

            ui.add_space(10.0);

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let list_w = (ui.available_width() - 6.0).max(220.0);
                    let inner_w = (list_w - 28.0).max(180.0);
                    ui.set_width(list_w);

                    // 1. Background Service (No Password Prompts!)
                    card_frame().show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("BACKGROUND SERVICE")
                                    .size(10.0)
                                    .strong()
                                    .color(TEXT_DIM),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (lbl, col) = if app.service_active {
                                    ("Active · No prompts", ACCENT_SECURED)
                                } else if app.service_installed {
                                    ("Installed (stopped)", theme::ACCENT_CONNECTING)
                                } else {
                                    ("Not installed", TEXT_DIM)
                                };
                                ui.label(egui::RichText::new(lbl).size(10.5).color(col));
                            });
                        });
                        ui.add_space(5.0);
                        ui.label(
                            egui::RichText::new(if app.service_active {
                                "multivpn.service is running in the background. Connecting and switching servers requires zero password prompts."
                            } else {
                                "Linux requires root privileges to create WireGuard interfaces & routes. Install the background systemd service once so you never see the password prompt again."
                            })
                            .size(11.0)
                            .color(TEXT_SECONDARY),
                        );
                        ui.add_space(9.0);

                        if app.service_active || app.service_installed {
                            ui.horizontal(|ui| {
                                let half = (inner_w - 8.0) * 0.5;
                                if subtle_button(
                                    ui,
                                    if app.service_busy {
                                        "Working..."
                                    } else {
                                        "Reinstall / Update"
                                    },
                                    Some(half),
                                )
                                .clicked()
                                    && !app.service_busy
                                {
                                    app.install_background_service();
                                }
                                if danger_subtle_button(
                                    ui,
                                    "Uninstall Service",
                                    half,
                                    !app.service_busy,
                                )
                                .clicked()
                                {
                                    app.uninstall_background_service();
                                }
                            });
                        } else if primary_action_button(
                            ui,
                            if app.service_busy {
                                "Installing background service..."
                            } else {
                                "Install Background Service (1-Click)"
                            },
                            accent,
                            Color32::from_rgb(8, 12, 12),
                            !app.service_busy,
                        )
                        .clicked()
                        {
                            app.install_background_service();
                        }
                    });

                    ui.add_space(10.0);

                    // 2. Easy Split Tunneling Card
                    card_frame().show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("SPLIT TUNNELING")
                                    .size(10.0)
                                    .strong()
                                    .color(TEXT_DIM),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let apps_n = app
                                    .persisted
                                    .settings
                                    .excluded_apps
                                    .iter()
                                    .filter(|a| a.enabled)
                                    .count();
                                let ips_n = app.persisted.settings.excluded_ips.len();
                                ui.label(
                                    egui::RichText::new(format!("{apps_n} apps · {ips_n} IPs"))
                                        .size(10.5)
                                        .color(TEXT_DIM),
                                );
                            });
                        });
                        ui.add_space(6.0);
                        if setting_toggle_row(
                            ui,
                            "Bypass VPN for selected apps & IPs",
                            "Uses Linux cgroup v2 + nftables routing",
                            &mut app.persisted.settings.split_tunnel_enabled,
                            accent,
                        ) {
                            split_changed = true;
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if subtle_arrow_button(ui, "Configure Apps & IPs", inner_w).clicked() {
                                app.navigate(Screen::SplitTunnel);
                            }
                        });
                    });

                    ui.add_space(10.0);

                    // 3. Appearance, Background & Tunnel Card Customization
                    card_frame().show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.label(
                            egui::RichText::new("APPEARANCE & PRIVACY")
                                .size(10.0)
                                .strong()
                                .color(TEXT_DIM),
                        );
                        ui.add_space(8.0);

                        changed |= setting_toggle_row(
                            ui,
                            "Hide IP addresses (Privacy Mode)",
                            "Masks all IPs with dots (•••.•••.•••.•••)",
                            &mut app.persisted.settings.hide_ips,
                            accent,
                        );

                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new("Dashboard Background")
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        );
                        ui.add_space(6.0);

                        // 2x2 grid for BackgroundStyle
                        let half = (inner_w - 6.0) * 0.5;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for bg_style in [BackgroundStyle::WorldMap, BackgroundStyle::AmbientMesh] {
                                let active = app.persisted.settings.background_style == bg_style;
                                if choice_pill(ui, bg_style.label(), half, active, accent).clicked() {
                                    app.persisted.settings.background_style = bg_style;
                                    changed = true;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for bg_style in [BackgroundStyle::TopoGrid, BackgroundStyle::PureObsidian] {
                                let active = app.persisted.settings.background_style == bg_style;
                                if choice_pill(ui, bg_style.label(), half, active, accent).clicked() {
                                    app.persisted.settings.background_style = bg_style;
                                    changed = true;
                                }
                            }
                        });

                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new("Accent Color")
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            for t in AccentTheme::ALL {
                                let active = app.persisted.settings.accent_theme == t;
                                if accent_swatch_pill(ui, t, active).clicked() {
                                    app.persisted.settings.accent_theme = t;
                                    changed = true;
                                }
                            }
                        });

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("TUNNEL CARD FIELDS")
                                .size(10.0)
                                .strong()
                                .color(TEXT_DIM),
                        );
                        ui.add_space(6.0);

                        let tc = &mut app.persisted.settings.tunnel_card;
                        changed |= setting_toggle_row(
                            ui,
                            "Show Tunnel Info Card",
                            "Display live IP & speed telemetry on Dashboard",
                            &mut tc.visible,
                            accent,
                        );
                        if tc.visible {
                            ui.add_space(6.0);
                            changed |= compact_toggle_row(ui, "Public Exit IP (Out)", &mut tc.show_exit_ip, accent);
                            changed |= compact_toggle_row(ui, "Local Tunnel IP (In)", &mut tc.show_local_ip, accent);
                            changed |= compact_toggle_row(ui, "WireGuard Entry Endpoint", &mut tc.show_entry_ip, accent);
                            changed |= compact_toggle_row(ui, "Live Transfer Speeds (RX/TX)", &mut tc.show_speeds, accent);
                            changed |= compact_toggle_row(ui, "Total Data Transferred", &mut tc.show_totals, accent);
                            changed |= compact_toggle_row(ui, "Connection Uptime", &mut tc.show_uptime, accent);
                            changed |= compact_toggle_row(ui, "Handshake Status", &mut tc.show_handshake, accent);
                        }
                    });

                    ui.add_space(10.0);

                    // 4. Security & Routing Card
                    card_frame().show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.label(
                            egui::RichText::new("SECURITY & TUNNEL")
                                .size(10.0)
                                .strong()
                                .color(TEXT_DIM),
                        );
                        ui.add_space(8.0);

                        changed |= setting_toggle_row(
                            ui,
                            "Kill Switch (nftables)",
                            "Block non-VPN traffic while connected",
                            &mut app.persisted.settings.kill_switch,
                            accent,
                        );
                        ui.add_space(8.0);
                        changed |= setting_toggle_row(
                            ui,
                            "Local network sharing",
                            "Allow LAN access (192.168/10/172.16)",
                            &mut app.persisted.settings.allow_lan,
                            accent,
                        );
                        ui.add_space(8.0);
                        changed |= setting_toggle_row(
                            ui,
                            "IPv6 in tunnel (Mullvad)",
                            "Disabled & leak-blocked on PIA automatically",
                            &mut app.persisted.settings.enable_ipv6,
                            accent,
                        );
                    });

                    ui.add_space(10.0);

                    // 5. DNS Card
                    card_frame().show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.label(
                            egui::RichText::new("DNS RESOLUTION")
                                .size(10.0)
                                .strong()
                                .color(TEXT_DIM),
                        );
                        ui.add_space(8.0);

                        let modes = [
                            ("Provider Default (recommended)", DnsMode::ProviderDefault),
                            ("Mullvad Ad Blocker (100.64.0.1)", DnsMode::MullvadAdBlock),
                            ("Mullvad Ads + Trackers", DnsMode::MullvadAdTrackerBlock),
                            (
                                "Mullvad Ads + Trackers + Malware",
                                DnsMode::MullvadAdTrackerMalwareBlock,
                            ),
                        ];

                        for (label, mode) in modes {
                            let active = app.persisted.settings.dns_mode == mode;
                            if radio_row(ui, inner_w, label, active, accent) {
                                app.persisted.settings.dns_mode = mode;
                                changed = true;
                            }
                        }

                        let custom_active =
                            matches!(app.persisted.settings.dns_mode, DnsMode::Custom(_));
                        if radio_row(ui, inner_w, "Custom DNS Server", custom_active, accent) {
                            app.persisted.settings.dns_mode =
                                DnsMode::Custom(app.persisted.settings.custom_dns_input.clone());
                            changed = true;
                        }

                        if custom_active {
                            ui.add_space(4.0);
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 34.0), Sense::hover());
                            ui.painter().rect(
                                rect,
                                CornerRadius::same(7),
                                BG_INPUT,
                                Stroke::new(1.0_f32, BORDER_SUBTLE),
                                StrokeKind::Inside,
                            );
                            let (resp, _) = add_centered_singleline(
                                ui,
                                rect,
                                10.0,
                                10.0,
                                ui.id().with("custom_dns_edit"),
                                &mut app.persisted.settings.custom_dns_input,
                                "1.1.1.1, 9.9.9.9",
                                FontId::new(12.0, FontFamily::Proportional),
                                false,
                            );
                            if resp.changed() {
                                app.persisted.settings.dns_mode = DnsMode::Custom(
                                    app.persisted.settings.custom_dns_input.clone(),
                                );
                                changed = true;
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // 6. WireGuard Port & Config Export
                    card_frame().show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.label(
                            egui::RichText::new("WIREGUARD")
                                .size(10.0)
                                .strong()
                                .color(TEXT_DIM),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Mullvad UDP Port (PIA always uses 1337)")
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        );
                        ui.add_space(6.0);

                        let ports: &[(u16, &str)] = &[
                            (51820, "51820"),
                            (53, "53"),
                            (123, "123"),
                            (4000, "4000"),
                            (40000, "40000"),
                        ];
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            for (port, lbl) in ports {
                                let active = app.persisted.settings.mullvad_wg_port == *port;
                                if port_pill(ui, lbl, active, accent).clicked() {
                                    app.persisted.settings.mullvad_wg_port = *port;
                                    changed = true;
                                }
                            }
                        });

                        ui.add_space(10.0);
                        if subtle_button(ui, "Export WireGuard .conf for selected server", None)
                            .clicked()
                        {
                            app.export_selected_config();
                        }
                    });

                    if let Some((title, conf)) = app.exported_conf.clone() {
                        ui.add_space(10.0);
                        card_frame().show(ui, |ui| {
                            ui.set_width(inner_w);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&title)
                                        .size(12.0)
                                        .strong()
                                        .color(accent),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if subtle_button(ui, "Close", Some(54.0)).clicked() {
                                        app.exported_conf = None;
                                    }
                                    if subtle_button(ui, "Copy", Some(54.0)).clicked() {
                                        ui.ctx().copy_text(conf.clone());
                                        app.set_notice("WireGuard config copied to clipboard");
                                    }
                                });
                            });
                            ui.add_space(6.0);
                            let mut readonly = conf;
                            egui::Frame::new()
                                .fill(BG_INPUT)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut readonly)
                                            .font(FontId::monospace(10.5))
                                            .frame(false)
                                            .desired_rows(9)
                                            .desired_width((inner_w - 16.0).max(160.0)),
                                    );
                                });
                        });
                    }

                    ui.add_space(10.0);

                    // 7. Activity Logs
                    card_frame().show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "ACTIVITY LOG ({})",
                                    app.logs.len()
                                ))
                                .size(10.0)
                                .strong()
                                .color(TEXT_DIM),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if subtle_button(
                                    ui,
                                    if app.show_logs { "Hide" } else { "Show" },
                                    Some(56.0),
                                )
                                .clicked()
                                {
                                    app.show_logs = !app.show_logs;
                                }
                            });
                        });

                        if app.show_logs {
                            ui.add_space(6.0);
                            egui::Frame::new()
                                .fill(BG_INPUT)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_width((inner_w - 16.0).max(160.0));
                                    egui::ScrollArea::vertical()
                                        .max_height(150.0)
                                        .stick_to_bottom(true)
                                        .show(ui, |ui| {
                                            for line in &app.logs {
                                                ui.label(
                                                    egui::RichText::new(line)
                                                        .size(10.0)
                                                        .monospace()
                                                        .color(TEXT_SECONDARY),
                                                );
                                            }
                                        });
                                });
                        }
                    });

                    ui.add_space(16.0);
                });
        });

    if split_changed {
        app.apply_split_tunnel_live();
    } else if changed {
        app.save_state();
    }
}

fn setting_toggle_row(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    val: &mut bool,
    accent: Color32,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(egui::RichText::new(title).size(12.5).color(TEXT_PRIMARY));
            ui.label(egui::RichText::new(subtitle).size(10.5).color(TEXT_DIM));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if toggle_switch_colored(ui, val, accent).changed() {
                changed = true;
            }
        });
    });
    changed
}

fn compact_toggle_row(ui: &mut Ui, title: &str, val: &mut bool, accent: Color32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(11.5).color(TEXT_SECONDARY));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if toggle_switch_colored(ui, val, accent).changed() {
                changed = true;
            }
        });
    });
    ui.add_space(3.0);
    changed
}

fn choice_pill(
    ui: &mut Ui,
    label: &str,
    width: f32,
    active: bool,
    accent: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
        let a = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("a"), active, 0.14);
        let bg = lerp_color(
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            with_alpha(accent, 34),
            a,
        );
        let border = lerp_color(
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, h),
            accent.linear_multiply(0.75),
            a,
        );
        let fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, a.max(h * 0.7));
        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(11.5, FontFamily::Proportional),
            fg,
        );
    }
    resp
}

fn accent_swatch_pill(ui: &mut Ui, theme_choice: AccentTheme, active: bool) -> egui::Response {
    let col = theme::accent_color(theme_choice);
    let label = theme_choice.label();
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY);
    let w = galley.size().x + 28.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
        let a = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("a"), active, 0.14);
        let bg = lerp_color(
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            with_alpha(col, 34),
            a,
        );
        let border = lerp_color(
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, h),
            col.linear_multiply(0.8),
            a,
        );
        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter()
            .circle_filled(Pos2::new(rect.left() + 11.0, rect.center().y), 4.2, col);
        ui.painter().text(
            Pos2::new(rect.left() + 20.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            if active { TEXT_PRIMARY } else { TEXT_SECONDARY },
        );
    }
    resp
}

fn danger_subtle_button(ui: &mut Ui, label: &str, width: f32, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(width, 34.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), enabled && resp.hovered(), 0.12);
        let bg = lerp_color(
            Color32::from_rgb(42, 20, 24),
            Color32::from_rgb(132, 38, 44),
            h,
        );
        ui.painter().rect(
            rect,
            CornerRadius::same(8),
            bg,
            Stroke::new(1.0_f32, ACCENT_UNSECURED.linear_multiply(0.5)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(12.0, FontFamily::Proportional),
            if enabled {
                lerp_color(ACCENT_UNSECURED, Color32::WHITE, h)
            } else {
                TEXT_DIM
            },
        );
    }
    resp
}

fn radio_row(ui: &mut Ui, width: f32, label: &str, active: bool, accent: Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
        let active_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("a"), active, 0.14);

        if hover_t > 0.01 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(6),
                lerp_color(Color32::TRANSPARENT, BG_HOVER, hover_t * 0.7),
            );
        }

        let circle_c = Pos2::new(rect.left() + 12.0, rect.center().y);
        ui.painter().circle_stroke(
            circle_c,
            6.0,
            Stroke::new(1.4_f32, lerp_color(TEXT_DIM, accent, active_t)),
        );
        if active_t > 0.05 {
            ui.painter()
                .circle_filled(circle_c, 3.2 * active_t, accent);
        }

        ui.painter().text(
            Pos2::new(rect.left() + 26.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::new(12.0, FontFamily::Proportional),
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, active_t.max(hover_t * 0.7)),
        );
    }
    resp.clicked()
}

fn port_pill(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> egui::Response {
    let w = (label.len() as f32 * 7.2 + 18.0).max(44.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
        let a = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("a"), active, 0.14);

        let bg = lerp_color(
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            with_alpha(accent, 34),
            a,
        );
        let border = lerp_color(
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, h),
            accent.linear_multiply(0.7),
            a,
        );
        let fg = lerp_color(TEXT_PRIMARY, accent, a);
        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(11.5),
            fg,
        );
    }
    resp
}
