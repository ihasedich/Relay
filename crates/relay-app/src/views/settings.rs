use crate::app::{RelayApp, SettingsTab};
use crate::theme::{
    self, add_centered_singleline, card_frame, centered_column, ease_out_quint, lerp_color,
    toggle_switch_colored, with_alpha, ACCENT_CONNECTING, ACCENT_SECURED, ACCENT_UNSECURED,
    BG_CARD_ALT, BG_HOVER, BG_INPUT, BORDER_STRONG, BORDER_SUBTLE, TEXT_DIM, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Layout, Pos2, Rect,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use relay_core::{AccentTheme, BackgroundStyle, DnsMode, EffectLevel, FlatFill, SurfaceTheme};

pub fn render_settings(app: &mut RelayApp, ui: &mut Ui) {
    let mut changed = false;

    let panel_size = ui.available_size();
    let content_w = (panel_size.x - 28.0).clamp(280.0, 520.0);
    let accent = app.accent();

    let active_idx = match app.settings_tab {
        SettingsTab::General => 0,
        SettingsTab::Appearance => 1,
        SettingsTab::Accounts => 2,
    };

    centered_column(ui, content_w, 10.0, 8.0, |ui| {
        if let Some(new_idx) =
            theme::segmented_tabs(ui, &["General", "Appearance", "Accounts"], active_idx, accent)
        {
            app.settings_tab = match new_idx {
                0 => SettingsTab::General,
                1 => SettingsTab::Appearance,
                _ => SettingsTab::Accounts,
            };
        }
    });

    let tab = app.settings_tab as u8;
    egui::ScrollArea::vertical()
        .id_salt(("settings", tab, app.account_provider))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            centered_column(ui, content_w, 2.0, 14.0, |ui| {
                ui.push_id(tab, |ui| {
                    let inner_w = (content_w - 30.0).max(200.0);
                    match app.settings_tab {
                        SettingsTab::General => {
                            changed |= render_general_tab(app, ui, content_w, inner_w, accent);
                        }
                        SettingsTab::Appearance => {
                            changed |= render_appearance_tab(app, ui, inner_w, accent, panel_size);
                        }
                        SettingsTab::Accounts => {
                            crate::views::accounts::render_accounts_content(app, ui, content_w);
                        }
                    }
                });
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
        let row_h = if stacked { 22.0 } else { 26.0 };
        theme::aligned_row(ui, inner_w, row_h, |ui| {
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
            inner_w,
            "Auto-connect fastest",
            &mut app.persisted.settings.auto_connect_fastest,
            accent,
        );
        changed |= clean_toggle_row(
            ui,
            inner_w,
            "Auto-reconnect",
            &mut app.persisted.settings.auto_reconnect,
            accent,
        );
        changed |= clean_toggle_row(
            ui,
            inner_w,
            "Kill switch",
            &mut app.persisted.settings.kill_switch,
            accent,
        );
        changed |= clean_toggle_row(
            ui,
            inner_w,
            "Local network (LAN)",
            &mut app.persisted.settings.allow_lan,
            accent,
        );
        changed |= clean_toggle_row(
            ui,
            inner_w,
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
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::aligned_row(ui, inner_w, 26.0, |ui| {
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

        theme::animated_reveal(
            ui,
            ui.id().with("custom_dns_reveal"),
            custom_active,
            0.20,
            |ui| {
                ui.add_space(8.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 32.0), Sense::hover());
                let focus_id = ui.id().with("custom_dns_edit");
                let focused = ui.memory(|m| m.has_focus(focus_id));
                let focus_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                    focus_id.with("f"),
                    focused,
                    0.14,
                ));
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
            },
        );

        ui.add_space(8.0);
        let (mtu_div_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
        ui.painter().line_segment(
            [mtu_div_rect.left_center(), mtu_div_rect.right_center()],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );
        ui.add_space(8.0);
        let cur_mtu = app.persisted.settings.wireguard_mtu;
        theme::aligned_row(ui, inner_w, 26.0, |ui| {
            ui.label(egui::RichText::new("MTU").size(12.5).color(TEXT_PRIMARY))
                .on_hover_text("WireGuard packet size (lower if websites hang on cellular, PPPoE, or DS-Lite)");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (label, val) in [("1280", 1280u16), ("1320", 1320u16), ("1380", 1380u16), ("Auto", 0u16)] {
                    let active = cur_mtu == val;
                    if inline_choice_pill(ui, label, active, accent).clicked() && !active {
                        app.persisted.settings.wireguard_mtu = val;
                        changed = true;
                    }
                }
            });
        });

        ui.add_space(6.0);
        let cur_port = app.persisted.settings.wireguard_port;
        theme::aligned_row(ui, inner_w, 26.0, |ui| {
            ui.label(egui::RichText::new("Port").size(12.5).color(TEXT_PRIMARY))
                .on_hover_text("WireGuard UDP port for Mullvad & Proton (try 443 or 53 on restricted Wi-Fi; Auto falls back automatically)");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (label, val) in [("53", 53u16), ("443", 443u16), ("51820", 51820u16), ("Auto", 0u16)] {
                    let active = cur_port == val;
                    if inline_choice_pill(ui, label, active, accent).clicked() && !active {
                        app.persisted.settings.wireguard_port = val;
                        if val == 0 {
                            app.persisted.settings.mullvad_wg_port = 0;
                        }
                        changed = true;
                    }
                }
            });
        });

        let needs_reconnect = app.needs_reconnect_for_settings();
        let mut trigger_reconnect = false;
        theme::animated_reveal(
            ui,
            ui.id().with("reconnect_apply_reveal"),
            needs_reconnect,
            0.18,
            |ui| {
                ui.add_space(8.0);
                let (r_div, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
                ui.painter().line_segment(
                    [r_div.left_center(), r_div.right_center()],
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                );
                ui.add_space(8.0);
                theme::aligned_row(ui, inner_w, 26.0, |ui| {
                    ui.label(
                        egui::RichText::new("Reconnect to apply tunnel changes")
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if inline_choice_pill(ui, "Reconnect", true, accent).clicked() {
                            trigger_reconnect = true;
                        }
                    });
                });
            },
        );
        if trigger_reconnect {
            app.reconnect_current();
        }
    });

    ui.add_space(10.0);

    // 3. Tools — compact side-by-side footer row + animated collapsible drawers
    let prev_sy = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;

    let half = (content_w - 8.0) * 0.5;
    let logs_were_open = app.show_logs;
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

    let export_cache_id = ui.id().with("exported_conf_cache");
    if let Some(pair) = &app.exported_conf {
        ui.ctx()
            .data_mut(|d| d.insert_temp(export_cache_id, pair.clone()));
    }
    let export_open = app.exported_conf.is_some();
    let mut export_rendered = false;
    theme::animated_reveal(
        ui,
        ui.id().with("export_conf_reveal"),
        export_open,
        0.22,
        |ui| {
            export_rendered = true;
            ui.spacing_mut().item_spacing.y = prev_sy;
            let cached: Option<(String, String)> = app
                .exported_conf
                .clone()
                .or_else(|| ui.ctx().data(|d| d.get_temp(export_cache_id)));
            if let Some((title, conf)) = cached {
                ui.add_space(10.0);
                card_frame().show(ui, |ui| {
                    ui.set_width(inner_w);
                    theme::aligned_row(ui, inner_w, 26.0, |ui| {
                        ui.label(egui::RichText::new(&title).size(12.0).strong().color(accent));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if compact_pill_button(ui, "Close", export_open).clicked() {
                                app.exported_conf = None;
                            }
                            if compact_pill_button(ui, "Copy", export_open).clicked() {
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
        },
    );
    if !export_open && !export_rendered {
        ui.ctx()
            .data_mut(|d| d.remove::<(String, String)>(export_cache_id));
    }

    let logs_t = theme::animated_reveal(
        ui,
        ui.id().with("logs_viewer_reveal"),
        app.show_logs,
        0.20,
        |ui| {
            ui.spacing_mut().item_spacing.y = prev_sy;
            ui.add_space(10.0);
            card_frame().show(ui, |ui| {
                ui.set_width(inner_w);
                theme::aligned_row(ui, inner_w, 26.0, |ui| {
                    ui.label(
                        egui::RichText::new(format!("Logs ({})", app.logs.len()))
                            .size(12.0)
                            .strong()
                            .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if compact_pill_button(ui, "Hide", app.show_logs).clicked() {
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
                            // Keep the viewport independent of the animated outer clip.
                            egui::ScrollArea::vertical()
                                .id_salt("log_lines")
                                .min_scrolled_height(150.0)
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
        },
    );

    // Follow the reveal only until it opens. The user can then scroll freely.
    if app.show_logs && (!logs_were_open || logs_t < 1.0) {
        ui.scroll_to_cursor_animation(None, egui::style::ScrollAnimation::none());
    }
    ui.spacing_mut().item_spacing.y = prev_sy;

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
    mut dashboard_size: Vec2,
) -> bool {
    let mut changed = false;

    // 1. Theme & background card
    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);

        changed |= clean_toggle_row(
            ui,
            inner_w,
            "Hide IPs",
            &mut app.persisted.settings.hide_ips,
            accent,
        );
        changed |= clean_toggle_row(
            ui,
            inner_w,
            "Reduce motion",
            &mut app.persisted.settings.reduce_motion,
            accent,
        );
        let hidden = &mut app.persisted.settings.hide_title_bar;
        if clean_toggle_row(ui, inner_w, "Hide title bar", hidden, accent) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Decorations(!*hidden));
            changed = true;
        }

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

        // Settings occupies the same panel as the VPN screen, minus its bottom dock.
        if let Some(dock) = egui::panel::PanelState::load(ui.ctx(), "dashboard_dock".into()) {
            dashboard_size.y -= dock.size().y;
        }
        dashboard_size.x = dashboard_size.x.max(1.0);
        dashboard_size.y = dashboard_size.y.max(1.0);
        let width = (inner_w - 18.0) * 0.25 - 8.0;
        let height = (width * dashboard_size.y / dashboard_size.x).clamp(48.0, 108.0);
        let size = Vec2::new(width, height);
        let scale = (width / dashboard_size.x).max(height / dashboard_size.y);
        let connected = matches!(app.connection, crate::app::ConnectionState::Connected { .. });
        let background = theme::Background {
            effects: app.persisted.settings.background_effects,
            accent,
            surface: app.surface_base(),
            connected,
            relay_coords: app.active_or_selected_relay().and_then(|r| r.effective_coords()),
            zoom: if connected { 1.0 } else { 0.0 },
        };
        let card = &app.persisted.settings.tunnel_card;
        let telemetry = if connected && card.visible { 1.0 } else { 0.0 };
        let layout = super::dashboard::hero_layout(dashboard_size.y, telemetry, card);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (style, label) in bg_options {
                let active = app.persisted.settings.background_style == style;
                let response = background_option(ui, label, size, active, accent, |p, preview| {
                    let scene = Rect::from_center_size(preview.center(), dashboard_size * scale);
                    let center = scene.center_top() + Vec2::new(
                        0.0, (layout.top_pad + layout.diameter * 0.5) * scale,
                    );
                    let fill = if style == BackgroundStyle::PureObsidian {
                        theme::flat_surface(background.surface, accent, background.effects.flat_fill)
                    } else {
                        background.surface
                    };
                    p.rect_filled(preview, 3, fill);
                    background.paint(p, scene, center, style, scale);
                });
                if response.clicked() {
                    app.persisted.settings.background_style = style;
                    changed = true;
                }
            }
        });

        let settings = &mut app.persisted.settings;
        let effects = &mut settings.background_effects;
        let levels = [EffectLevel::Low, EffectLevel::Normal, EffectLevel::High];
        match settings.background_style {
            BackgroundStyle::WorldMap => {}
            BackgroundStyle::AmbientMesh => {
                changed |= effect_choice(ui, inner_w, "Strength", ["Soft", "Normal", "Bright"],
                    levels, &mut effects.glow_strength, accent);
                changed |= effect_choice(ui, inner_w, "Spread", ["Small", "Normal", "Wide"],
                    levels, &mut effects.glow_spread, accent);
            }
            BackgroundStyle::TopoGrid => {
                changed |= effect_choice(ui, inner_w, "Spacing", ["Tight", "Normal", "Wide"],
                    levels, &mut effects.radar_spacing, accent);
                changed |= clean_toggle_row(ui, inner_w, "Dot grid", &mut effects.radar_dots, accent);
            }
            BackgroundStyle::PureObsidian => {
                changed |= effect_choice(ui, inner_w, "Fill", ["Surface", "Black", "Tinted"],
                    [FlatFill::Surface, FlatFill::Black, FlatFill::Tinted], &mut effects.flat_fill, accent);
            }
        }

        // Surface tint presets + Custom picker
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("Surface")
                .size(11.5)
                .color(TEXT_SECONDARY),
        );
        ui.add_space(5.0);
        let custom_surface_rgb = app.persisted.settings.custom_surface_rgb;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for s in SurfaceTheme::ALL {
                let active = app.persisted.settings.surface_theme == s;
                let swatch = theme::surface_base_color(s, custom_surface_rgb);
                if surface_swatch_pill(ui, s.label(), swatch, accent, active).clicked() {
                    app.persisted.settings.surface_theme = s;
                    changed = true;
                }
            }
        });

        let custom_surface_open = app.persisted.settings.surface_theme == SurfaceTheme::Custom;
        let prev_sy = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::animated_reveal(
            ui,
            ui.id().with("custom_surface_picker"),
            custom_surface_open,
            0.18,
            |ui| {
                ui.add_space(8.0);
                if custom_color_editor_row(
                    ui,
                    inner_w,
                    "custom_surface",
                    &mut app.persisted.settings.custom_surface_rgb,
                    &mut app.custom_surface_hex,
                    true,
                ) {
                    changed = true;
                }
            },
        );
        ui.spacing_mut().item_spacing.y = prev_sy;

        // Accent color presets + Custom picker
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("Accent")
                .size(11.5)
                .color(TEXT_SECONDARY),
        );
        ui.add_space(5.0);
        let custom_accent_rgb = app.persisted.settings.custom_accent_rgb;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
            for t in AccentTheme::ALL {
                let active = app.persisted.settings.accent_theme == t;
                let col = theme::accent_color_with_custom(t, custom_accent_rgb);
                if accent_swatch_pill(ui, t.label(), col, active).clicked() {
                    app.persisted.settings.accent_theme = t;
                    changed = true;
                }
            }
        });

        let custom_accent_open = app.persisted.settings.accent_theme == AccentTheme::Custom;
        let prev_sy2 = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        theme::animated_reveal(
            ui,
            ui.id().with("custom_accent_picker"),
            custom_accent_open,
            0.18,
            |ui| {
                ui.add_space(8.0);
                if custom_color_editor_row(
                    ui,
                    inner_w,
                    "custom_accent",
                    &mut app.persisted.settings.custom_accent_rgb,
                    &mut app.custom_accent_hex,
                    false,
                ) {
                    changed = true;
                }
            },
        );
        ui.spacing_mut().item_spacing.y = prev_sy2;
    });

    ui.add_space(10.0);

    if app.accent() != accent {
        app.refresh_logo(ui.ctx());
    }

    // 2. Dashboard telemetry card — master toggle + smoothly revealed wrapping chips
    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);
        let tc = &mut app.persisted.settings.tunnel_card;

        let prev_sy = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        changed |= clean_toggle_row(ui, inner_w, "Telemetry card", &mut tc.visible, accent);

        theme::animated_reveal(
            ui,
            ui.id().with("telemetry_chips_reveal"),
            tc.visible,
            0.20,
            |ui| {
                ui.spacing_mut().item_spacing.y = prev_sy;
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    changed |= theme::toggle_chip(ui, "Exit IP", &mut tc.show_exit_ip, accent)
                        .changed();
                    changed |= theme::toggle_chip(ui, "Tunnel IP", &mut tc.show_local_ip, accent)
                        .changed();
                    changed |= theme::toggle_chip(ui, "VPN server", &mut tc.show_entry_ip, accent)
                        .changed();
                    changed |= theme::toggle_chip(ui, "Speeds", &mut tc.show_speeds, accent)
                        .changed();
                    changed |= theme::toggle_chip(ui, "Totals", &mut tc.show_totals, accent)
                        .changed();
                    changed |= theme::toggle_chip(ui, "Uptime", &mut tc.show_uptime, accent)
                        .changed();
                    changed |=
                        theme::toggle_chip(ui, "Handshake", &mut tc.show_handshake, accent)
                            .changed();
                    changed |= theme::toggle_chip(ui, "Split status", &mut tc.show_split_status, accent)
                        .changed();
                });
            },
        );
        ui.spacing_mut().item_spacing.y = prev_sy;
    });

    changed
}

fn hover_press(ui: &Ui, id: egui::Id, hovered: bool, pressed: bool) -> (f32, f32) {
    let h = ease_out_quint(
        ui.ctx()
            .animate_bool_with_time(id.with("h"), hovered, 0.12),
    );
    let p = ease_out_quint(ui.ctx().animate_bool_with_time(
        id.with("p"),
        pressed,
        if pressed { 0.06 } else { 0.14 },
    ));
    (h, p)
}

fn clean_toggle_row(
    ui: &mut Ui,
    width: f32,
    title: &str,
    val: &mut bool,
    accent: Color32,
) -> bool {
    let mut changed = false;
    theme::aligned_row(ui, width, 30.0, |ui| {
        let (rect, label) = ui.allocate_exact_size(
            Vec2::new(width - 48.0, 30.0),
            Sense::click() - Sense::focusable_noninteractive(),
        );
        ui.painter().text(
            rect.left_center(), Align2::LEFT_CENTER, title, FontId::proportional(13.5), TEXT_PRIMARY,
        );
        if label.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *val = !*val;
            changed = true;
        }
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
        let (h, p) = hover_press(
            ui,
            resp.id,
            enabled && resp.hovered(),
            enabled && resp.is_pointer_button_down_on(),
        );
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            draw_rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if enabled { TEXT_PRIMARY } else { TEXT_DIM },
        );
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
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
        let (h, p) = hover_press(
            ui,
            resp.id,
            enabled && resp.hovered(),
            enabled && resp.is_pointer_button_down_on(),
        );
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
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            draw_rect.center(),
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
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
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
        let (h, p) = hover_press(
            ui,
            resp.id,
            enabled && resp.hovered(),
            enabled && resp.is_pointer_button_down_on(),
        );
        let bg = lerp_color(
            Color32::from_rgb(42, 20, 24),
            Color32::from_rgb(132, 38, 44),
            h,
        );
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, ACCENT_UNSECURED.linear_multiply(0.5)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            draw_rect.center(),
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
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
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
        let (h, p) = hover_press(ui, resp.id, resp.hovered(), resp.is_pointer_button_down_on());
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
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter()
            .text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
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
        let (h, p) = hover_press(ui, resp.id, resp.hovered(), resp.is_pointer_button_down_on());
        let a = theme::reveal_progress(ui.ctx(), resp.id.with("a"), active, 0.14);
        let bg = lerp_color(
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            lerp_color(BG_CARD_ALT, accent, 0.14),
            a,
        );
        let border = lerp_color(
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, h),
            accent.linear_multiply(0.7),
            a,
        );
        let fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, a.max(h * 0.75));
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.028 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(8),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            draw_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(11.5, FontFamily::Proportional),
            fg,
        );
    }
    theme::focus_ring(ui, &resp);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn effect_choice<T: Copy + Eq>(
    ui: &mut Ui,
    width: f32,
    label: &str,
    labels: [&str; 3],
    values: [T; 3],
    current: &mut T,
    accent: Color32,
) -> bool {
    let active = values.iter().position(|v| v == current).unwrap_or(0);
    let mut changed = false;
    ui.push_id(label, |ui| {
        theme::aligned_row(ui, width, 38.0, |ui| {
            ui.label(egui::RichText::new(label).size(12.5).color(TEXT_PRIMARY));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new((width - 72.0).min(260.0), 38.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        if let Some(i) = theme::segmented_tabs(ui, &labels, active, accent) {
                            *current = values[i];
                            changed = true;
                        }
                    },
                );
            });
        });
    });
    changed
}

fn background_option(
    ui: &mut Ui,
    label: &str,
    preview_size: Vec2,
    active: bool,
    accent: Color32,
    paint: impl FnOnce(&egui::Painter, Rect),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(preview_size + Vec2::new(8.0, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let border = if active {
            accent
        } else if resp.hovered() {
            BORDER_STRONG
        } else {
            BORDER_SUBTLE
        };
        let bg = if active {
            lerp_color(BG_CARD_ALT, accent, 0.16)
        } else {
            BG_CARD_ALT
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 7, bg);
        let preview = Rect::from_min_size(rect.min + Vec2::splat(4.0), preview_size);
        paint(&painter.with_clip_rect(preview), preview);
        painter.rect_stroke(rect, 7, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        painter.text(
            rect.center_bottom() - Vec2::new(0.0, 12.0),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.5),
            if active || resp.hovered() { TEXT_PRIMARY } else { TEXT_SECONDARY },
        );
    }
    theme::focus_ring(ui, &resp);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn accent_swatch_pill(ui: &mut Ui, label: &str, col: Color32, active: bool) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY);
    let w = galley.size().x + 25.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let (h, p) = hover_press(ui, resp.id, resp.hovered(), resp.is_pointer_button_down_on());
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
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter().circle_filled(
            Pos2::new(draw_rect.left() + 10.0, draw_rect.center().y),
            3.8,
            col,
        );
        ui.painter().text(
            Pos2::new(draw_rect.left() + 18.0, draw_rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, a.max(h * 0.7)),
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn surface_swatch_pill(
    ui: &mut Ui,
    label: &str,
    swatch: Color32,
    accent: Color32,
    active: bool,
) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY);
    let w = galley.size().x + 26.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let (h, p) = hover_press(ui, resp.id, resp.hovered(), resp.is_pointer_button_down_on());
        let a = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), active, 0.14),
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
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        let dot_center = Pos2::new(draw_rect.left() + 10.5, draw_rect.center().y);
        ui.painter().circle_filled(dot_center, 4.2, swatch);
        ui.painter()
            .circle_stroke(dot_center, 4.2, Stroke::new(1.0_f32, BORDER_STRONG));
        ui.painter().text(
            Pos2::new(draw_rect.left() + 19.0, draw_rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font,
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, a.max(h * 0.7)),
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Compact custom color bar: native HSV popup swatch + interactive Hue bar + `#RRGGBB` hex input.
fn custom_color_editor_row(
    ui: &mut Ui,
    width: f32,
    id_salt: &str,
    rgb: &mut [u8; 3],
    hex_buf: &mut String,
    dark_surface_mode: bool,
) -> bool {
    let mut changed = false;
    let row_h = 28.0;
    let hex_w = 82.0;
    let picker_w = 34.0;
    let gap = 8.0;
    let hue_w = (width - picker_w - hex_w - gap * 2.0).max(60.0);

    theme::aligned_row(ui, width, row_h, |ui| {
        ui.spacing_mut().item_spacing.x = gap;

        // 1. Clickable swatch opening egui full HSV color picker popup
        ui.allocate_ui_with_layout(
            Vec2::new(picker_w, row_h),
            Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| {
                if ui.color_edit_button_srgb(rgb).changed() {
                    *hex_buf = theme::format_hex_rgb(*rgb);
                    changed = true;
                }
            },
        );

        // 2. Smooth interactive rainbow Hue slider bar
        let (hue_rect, hue_resp) =
            ui.allocate_exact_size(Vec2::new(hue_w, row_h), Sense::click_and_drag());
        let (cur_h, cur_s, cur_v) = theme::rgb_to_hsv(*rgb);
        let bar_rect = Rect::from_center_size(hue_rect.center(), Vec2::new(hue_w, 10.0));

        if hue_resp.clicked() || hue_resp.dragged() {
            if let Some(pos) = hue_resp.interact_pointer_pos() {
                let t = ((pos.x - bar_rect.left()) / bar_rect.width().max(1.0)).clamp(0.0, 1.0);
                let new_h = t * 360.0;
                let (s, v) = if dark_surface_mode {
                    (cur_s.clamp(0.28, 0.72), cur_v.clamp(0.06, 0.16))
                } else {
                    (cur_s.max(0.55), cur_v.max(0.75))
                };
                *rgb = theme::hsv_to_rgb(new_h, s, v);
                *hex_buf = theme::format_hex_rgb(*rgb);
                changed = true;
            }
        }

        if ui.is_rect_visible(hue_rect) {
            const STEPS: usize = 24;
            let seg_w = bar_rect.width() / STEPS as f32;
            for i in 0..STEPS {
                let h_deg = (i as f32 + 0.5) / STEPS as f32 * 360.0;
                let c_arr = if dark_surface_mode {
                    theme::hsv_to_rgb(h_deg, 0.55, 0.28)
                } else {
                    theme::hsv_to_rgb(h_deg, 0.78, 0.94)
                };
                let seg = Rect::from_min_max(
                    Pos2::new(bar_rect.left() + i as f32 * seg_w, bar_rect.top()),
                    Pos2::new(
                        (bar_rect.left() + (i + 1) as f32 * seg_w + 0.5).min(bar_rect.right()),
                        bar_rect.bottom(),
                    ),
                );
                let cr = if i == 0 {
                    CornerRadius {
                        nw: 5,
                        sw: 5,
                        ne: 0,
                        se: 0,
                    }
                } else if i + 1 == STEPS {
                    CornerRadius {
                        nw: 0,
                        sw: 0,
                        ne: 5,
                        se: 5,
                    }
                } else {
                    CornerRadius::ZERO
                };
                ui.painter()
                    .rect_filled(seg, cr, Color32::from_rgb(c_arr[0], c_arr[1], c_arr[2]));
            }
            ui.painter().rect_stroke(
                bar_rect,
                CornerRadius::same(5),
                Stroke::new(1.0_f32, with_alpha(BORDER_STRONG, 150)),
                StrokeKind::Inside,
            );

            // Draggable thumb knob
            let thumb_x = bar_rect.left() + (cur_h / 360.0).clamp(0.0, 1.0) * bar_rect.width();
            let thumb_center = Pos2::new(thumb_x, bar_rect.center().y);
            ui.painter().circle_filled(
                thumb_center,
                6.5,
                Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
            );
            ui.painter().circle_stroke(
                thumb_center,
                6.5,
                Stroke::new(1.8_f32, Color32::WHITE),
            );
        }
        hue_resp.on_hover_cursor(CursorIcon::PointingHand);

        // 3. `#RRGGBB` hex text box
        let (hex_rect, _) = ui.allocate_exact_size(Vec2::new(hex_w, row_h), Sense::hover());
        let focus_id = ui.id().with(id_salt).with("hex");
        let focused = ui.memory(|m| m.has_focus(focus_id));
        let focus_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(focus_id.with("f"), focused, 0.14),
        );
        ui.painter().rect(
            hex_rect,
            CornerRadius::same(7),
            BG_INPUT,
            Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, focus_t)),
            StrokeKind::Inside,
        );
        let (hex_resp, _) = add_centered_singleline(
            ui,
            hex_rect,
            8.0,
            8.0,
            focus_id,
            hex_buf,
            "#7C6CFF",
            FontId::monospace(11.5),
            false,
        );
        if hex_resp.changed() {
            if let Some(parsed) = theme::parse_hex_rgb(hex_buf) {
                *rgb = parsed;
                changed = true;
            }
        } else if hex_resp.lost_focus() {
            *hex_buf = theme::format_hex_rgb(*rgb);
        }
    });

    changed
}
