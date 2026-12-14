use crate::app::{RelayApp, SettingsTab};
use crate::theme::{
    self, add_centered_singleline, card_frame, centered_column, ease_out_quint, lerp_color,
    toggle_switch_colored, with_alpha, ACCENT_CONNECTING, ACCENT_SECURED, ACCENT_UNSECURED,
    BG_CARD_ALT, BG_HOVER, BG_INPUT, BORDER_STRONG, BORDER_SUBTLE, TEXT_DIM, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use relay_core::{AccentTheme, BackgroundStyle, DnsMode};

pub fn render_settings(app: &mut RelayApp, ui: &mut Ui) {
    let mut changed = false;

    let avail_w = ui.available_width();
    let content_w = (avail_w - 28.0).clamp(280.0, 520.0);
    let accent = app.accent();

    centered_column(ui, content_w, 10.0, 8.0, |ui| {
        settings_tab_bar(ui, &mut app.settings_tab, content_w, accent);
    });

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            centered_column(ui, content_w, 2.0, 14.0, |ui| {
                let inner_w = (content_w - 28.0).max(200.0);
                match app.settings_tab {
                    SettingsTab::General => {
                        changed |= render_general_tab(app, ui, content_w, inner_w, accent);
                    }
                    SettingsTab::Appearance => {
                        changed |= render_appearance_tab(app, ui, inner_w, accent);
                    }
                    SettingsTab::Accounts => {
                        crate::views::accounts::render_accounts_content(app, ui, content_w);
                    }
                }
            });
        });

    if changed {
        app.save_state();
    }
}

fn render_general_tab(
    app: &mut RelayApp,
    ui: &mut Ui,
    content_w: f32,
    inner_w: f32,
    accent: Color32,
) -> bool {
    let mut changed = false;

    // 1. Background daemon — single compact row
    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);
        let (badge_lbl, badge_col) = if app.service_active {
            ("Active", ACCENT_SECURED)
        } else if app.service_installed {
            ("Stopped", ACCENT_CONNECTING)
        } else {
            ("Off", TEXT_DIM)
        };

        let stacked = inner_w < 305.0 && (app.service_active || app.service_installed);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                egui::RichText::new("Background daemon")
                    .size(12.5)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            status_badge(ui, badge_lbl, badge_col);

            if !stacked {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    render_daemon_actions(app, ui, accent);
                });
            }
        });

        if stacked {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                render_daemon_actions(app, ui, accent);
            });
        }
    });

    ui.add_space(10.0);

    // 2. Tunnel & security — tight rows, inline DNS selector
    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);
        ui.spacing_mut().item_spacing.y = 8.0;

        changed |= clean_toggle_row(
            ui,
            "Kill switch",
            &mut app.persisted.settings.kill_switch,
            accent,
        );
        changed |= clean_toggle_row(
            ui,
            "Local network (LAN)",
            &mut app.persisted.settings.allow_lan,
            accent,
        );
        changed |= clean_toggle_row(
            ui,
            "IPv6 (Mullvad)",
            &mut app.persisted.settings.enable_ipv6,
            accent,
        );

        // Hairline divider before DNS
        let (div_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
        ui.painter().line_segment(
            [div_rect.left_center(), div_rect.right_center()],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        let custom_active = matches!(app.persisted.settings.dns_mode, DnsMode::Custom(_));
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("DNS").size(12.5).color(TEXT_PRIMARY));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if inline_choice_pill(ui, "Custom", custom_active, accent).clicked()
                    && !custom_active
                {
                    app.persisted.settings.dns_mode =
                        DnsMode::Custom(app.persisted.settings.custom_dns_input.clone());
                    changed = true;
                }
                if inline_choice_pill(ui, "Default", !custom_active, accent).clicked()
                    && custom_active
                {
                    app.persisted.settings.dns_mode = DnsMode::ProviderDefault;
                    changed = true;
                }
            });
        });

        if custom_active {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 32.0), Sense::hover());
            let focus_id = ui.id().with("custom_dns_edit");
            let focused = ui.memory(|m| m.has_focus(focus_id));
            let focus_t = ui
                .ctx()
                .animate_bool_with_time(focus_id.with("f"), focused, 0.14);
            ui.painter().rect(
                rect,
                CornerRadius::same(7),
                BG_INPUT,
                Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, focus_t)),
                StrokeKind::Inside,
            );
            let (resp, _) = add_centered_singleline(
                ui,
                rect,
                10.0,
                10.0,
                focus_id,
                &mut app.persisted.settings.custom_dns_input,
                "1.1.1.1, 1.0.0.1",
                FontId::monospace(12.0),
                false,
            );
            if resp.changed() {
                app.persisted.settings.dns_mode =
                    DnsMode::Custom(app.persisted.settings.custom_dns_input.clone());
                changed = true;
            }
        }
    });

    ui.add_space(10.0);

    // 3. Tools — compact side-by-side footer row
    let half = (content_w - 8.0) * 0.5;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if footer_tool_button(ui, "Export .conf", half, app.exported_conf.is_some(), accent)
            .clicked()
        {
            if app.exported_conf.is_some() {
                app.exported_conf = None;
            } else {
                app.export_selected_config();
            }
        }
        if footer_tool_button(ui, "Logs", half, app.show_logs, accent).clicked() {
            app.show_logs = !app.show_logs;
        }
    });

    if let Some((title, conf)) = app.exported_conf.clone() {
        ui.add_space(10.0);
        card_frame().show(ui, |ui| {
            ui.set_width(inner_w);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&title).size(12.0).strong().color(accent));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if compact_pill_button(ui, "Close", true).clicked() {
                        app.exported_conf = None;
                    }
                    if compact_pill_button(ui, "Copy", true).clicked() {
                        ui.ctx().copy_text(conf.clone());
                        app.set_notice("Copied WireGuard .conf");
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
                            .desired_rows(8)
                            .desired_width((inner_w - 16.0).max(160.0)),
                    );
                });
        });
    }

    if app.show_logs {
        ui.add_space(10.0);
        card_frame().show(ui, |ui| {
            ui.set_width(inner_w);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("Logs ({})", app.logs.len()))
                        .size(12.0)
                        .strong()
                        .color(TEXT_SECONDARY),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_pill_button(ui, "Hide", true).clicked() {
                        app.show_logs = false;
                    }
                });
            });
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(BG_INPUT)
                .corner_radius(CornerRadius::same(7))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width((inner_w - 16.0).max(160.0));
                    if app.logs.is_empty() {
                        ui.label(
                            egui::RichText::new("No log entries yet.")
                                .size(10.5)
                                .color(TEXT_DIM),
                        );
                    } else {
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
                    }
                });
        });
    }

    changed
}

fn render_daemon_actions(app: &mut RelayApp, ui: &mut Ui, accent: Color32) {
    if app.service_active || app.service_installed {
        if compact_danger_pill(ui, "Remove", !app.service_busy).clicked() {
            app.uninstall_background_service();
        }
        let upd_lbl = if app.service_busy { "..." } else { "Update" };
        if compact_pill_button(ui, upd_lbl, !app.service_busy).clicked() {
            app.install_background_service();
        }
    } else {
        let inst_lbl = if app.service_busy {
            "Installing..."
        } else {
            "Install"
        };
        if compact_accent_pill(ui, inst_lbl, accent, !app.service_busy).clicked() {
            app.install_background_service();
        }
    }
}

fn render_appearance_tab(
    app: &mut RelayApp,
    ui: &mut Ui,
    inner_w: f32,
    accent: Color32,
) -> bool {
    let mut changed = false;

    // 1. Theme & background card
    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);

        changed |= clean_toggle_row(
            ui,
            "Hide IPs",
            &mut app.persisted.settings.hide_ips,
            accent,
        );

        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("Background")
                .size(11.5)
                .color(TEXT_SECONDARY),
        );
        ui.add_space(5.0);

        let bg_options = [
            (BackgroundStyle::WorldMap, "Map"),
            (BackgroundStyle::AmbientMesh, "Glow"),
            (BackgroundStyle::TopoGrid, "Radar"),
            (BackgroundStyle::PureObsidian, "Flat"),
        ];

        if inner_w >= 270.0 {
            let gap = 6.0;
            let pill_w = (inner_w - gap * 3.0) * 0.25;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (style, lbl) in bg_options {
                    let active = app.persisted.settings.background_style == style;
                    if choice_pill(ui, lbl, pill_w, active, accent).clicked() {
                        app.persisted.settings.background_style = style;
                        changed = true;
                    }
                }
            });
        } else {
            let half = (inner_w - 6.0) * 0.5;
            for pair in bg_options.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for &(style, lbl) in pair {
                        let active = app.persisted.settings.background_style == style;
                        if choice_pill(ui, lbl, half, active, accent).clicked() {
                            app.persisted.settings.background_style = style;
                            changed = true;
                        }
                    }
                });
                ui.add_space(5.0);
            }
        }

        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("Accent")
                .size(11.5)
                .color(TEXT_SECONDARY),
        );
        ui.add_space(5.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for t in AccentTheme::ALL {
                let active = app.persisted.settings.accent_theme == t;
                if accent_swatch_pill(ui, t, active).clicked() {
                    app.persisted.settings.accent_theme = t;
                    changed = true;
                }
            }
        });
    });

    ui.add_space(10.0);

    // 2. Dashboard telemetry card — master toggle + compact wrapping chips
    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);
        let tc = &mut app.persisted.settings.tunnel_card;

        changed |= clean_toggle_row(ui, "Telemetry card", &mut tc.visible, accent);

        if tc.visible {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                changed |= toggle_chip(ui, "Exit IP", &mut tc.show_exit_ip, accent);
                changed |= toggle_chip(ui, "Local IP", &mut tc.show_local_ip, accent);
                changed |= toggle_chip(ui, "Entry", &mut tc.show_entry_ip, accent);
                changed |= toggle_chip(ui, "Speeds", &mut tc.show_speeds, accent);
                changed |= toggle_chip(ui, "Totals", &mut tc.show_totals, accent);
                changed |= toggle_chip(ui, "Uptime", &mut tc.show_uptime, accent);
                changed |= toggle_chip(ui, "Handshake", &mut tc.show_handshake, accent);
            });
        }
    });

    changed
}

fn settings_tab_bar(ui: &mut Ui, current: &mut SettingsTab, width: f32, accent: Color32) {
    let tabs = [
        (SettingsTab::General, "General"),
        (SettingsTab::Appearance, "Appearance"),
        (SettingsTab::Accounts, "Accounts"),
    ];
    let height = 34.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        BG_INPUT,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let inner = rect.shrink(3.0);
    let seg_w = inner.width() / tabs.len() as f32;
    let active_idx = tabs
        .iter()
        .position(|(t, _)| *t == *current)
        .unwrap_or(0) as f32;
    let slide = ui
        .ctx()
        .animate_value_with_time(ui.id().with("settings_seg_slide"), active_idx, 0.16);

    let indicator = Rect::from_min_size(
        Pos2::new(inner.left() + slide * seg_w, inner.top()),
        Vec2::new(seg_w, inner.height()),
    );
    ui.painter().rect(
        indicator,
        CornerRadius::same(7),
        BG_CARD_ALT,
        Stroke::new(1.0_f32, lerp_color(BORDER_STRONG, accent, 0.30)),
        StrokeKind::Inside,
    );

    for (idx, (tab, label)) in tabs.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(inner.left() + idx as f32 * seg_w, inner.top()),
            Vec2::new(seg_w, inner.height()),
        );
        let resp = ui.interact(seg_rect, ui.id().with(("settings_tab", idx)), Sense::click());
        let active = *current == *tab;
        let h = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let fg = if active {
            TEXT_PRIMARY
        } else {
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h * 0.75)
        };
        ui.painter().text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::new(12.0, FontFamily::Proportional),
            fg,
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *current = *tab;
        }
    }
}

fn clean_toggle_row(ui: &mut Ui, title: &str, val: &mut bool, accent: Color32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(12.5).color(TEXT_PRIMARY));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if toggle_switch_colored(ui, val, accent).changed() {
                changed = true;
            }
        });
    });
    changed
}

fn status_badge(ui: &mut Ui, label: &str, color: Color32) {
    let font = FontId::new(10.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), color);
    let w = galley.size().x + 18.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 19.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            with_alpha(color, 26),
            Stroke::new(1.0_f32, with_alpha(color, 95)),
            StrokeKind::Inside,
        );
        ui.painter()
            .circle_filled(Pos2::new(rect.left() + 8.0, rect.center().y), 2.5, color);
        ui.painter().text(
            Pos2::new(rect.left() + 14.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            color,
        );
    }
}

fn compact_pill_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY);
    let w = (galley.size().x + 18.0).max(48.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 25.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if ui.is_rect_visible(rect) {
        let h = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("h"),
            enabled && resp.hovered(),
            0.12,
        ));
        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if enabled { TEXT_PRIMARY } else { TEXT_DIM },
        );
    }
    resp
}

fn compact_accent_pill(
    ui: &mut Ui,
    label: &str,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), accent);
    let w = (galley.size().x + 20.0).max(58.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 25.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if ui.is_rect_visible(rect) {
        let h = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("h"),
            enabled && resp.hovered(),
            0.12,
        ));
        let bg = if enabled {
            lerp_color(with_alpha(accent, 36), with_alpha(accent, 64), h)
        } else {
            BG_CARD_ALT
        };
        let border = if enabled {
            lerp_color(accent.linear_multiply(0.65), accent, h)
        } else {
            BORDER_SUBTLE
        };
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
            font,
            if enabled {
                lerp_color(accent, TEXT_PRIMARY, h * 0.5)
            } else {
                TEXT_DIM
            },
        );
    }
    resp
}

fn compact_danger_pill(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), ACCENT_UNSECURED);
    let w = (galley.size().x + 18.0).max(52.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 25.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if ui.is_rect_visible(rect) {
        let h = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("h"),
            enabled && resp.hovered(),
            0.12,
        ));
        let bg = lerp_color(
            Color32::from_rgb(42, 20, 24),
            Color32::from_rgb(132, 38, 44),
            h,
        );
        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, ACCENT_UNSECURED.linear_multiply(0.5)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if enabled {
                lerp_color(ACCENT_UNSECURED, Color32::WHITE, h)
            } else {
                TEXT_DIM
            },
        );
    }
    resp
}

fn inline_choice_pill(
    ui: &mut Ui,
    label: &str,
    active: bool,
    accent: Color32,
) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY);
    let w = (galley.size().x + 18.0).max(56.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 25.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let a = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), active, 0.14),
        );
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
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }
    resp
}

fn footer_tool_button(
    ui: &mut Ui,
    label: &str,
    width: f32,
    active: bool,
    accent: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let a = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), active, 0.14),
        );
        let bg = lerp_color(
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            with_alpha(accent, 28),
            a,
        );
        let border = lerp_color(
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, h),
            accent.linear_multiply(0.7),
            a,
        );
        let fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, a.max(h * 0.75));
        ui.painter().rect(
            rect,
            CornerRadius::same(8),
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

fn choice_pill(
    ui: &mut Ui,
    label: &str,
    width: f32,
    active: bool,
    accent: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let a = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), active, 0.14),
        );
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
    let w = galley.size().x + 25.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let a = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), active, 0.14),
        );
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
            .circle_filled(Pos2::new(rect.left() + 10.0, rect.center().y), 3.8, col);
        ui.painter().text(
            Pos2::new(rect.left() + 18.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, a.max(h * 0.7)),
        );
    }
    resp
}

fn toggle_chip(ui: &mut Ui, label: &str, val: &mut bool, accent: Color32) -> bool {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY);
    let w = galley.size().x + 26.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    let clicked = resp.clicked();
    if clicked {
        *val = !*val;
    }

    if ui.is_rect_visible(rect) {
        let h = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let a = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), *val, 0.14),
        );
        let bg = lerp_color(
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            with_alpha(accent, 30),
            a,
        );
        let border = lerp_color(
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, h),
            accent.linear_multiply(0.75),
            a,
        );
        let dot_col = lerp_color(TEXT_DIM, accent, a);
        let fg = lerp_color(TEXT_DIM, TEXT_PRIMARY, a.max(h * 0.55));

        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let dot_c = Pos2::new(rect.left() + 10.5, rect.center().y);
        if a > 0.15 {
            ui.painter().circle_filled(dot_c, 2.8 * a.min(1.0), dot_col);
        } else {
            ui.painter()
                .circle_stroke(dot_c, 2.6, Stroke::new(1.1_f32, dot_col));
        }

        ui.painter().text(
            Pos2::new(rect.left() + 18.5, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            fg,
        );
    }

    clicked
}
