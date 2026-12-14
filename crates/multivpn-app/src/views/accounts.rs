use crate::app::{MultiVpnApp, Screen};
use crate::theme::{
    add_centered_singleline, back_button, card_frame, ip_or_dots, lerp_color, paint_plus_icon,
    primary_action_button, provider_badge, subtle_button, with_alpha, ACCENT_SECURED,
    ACCENT_UNSECURED, ACCENT_UNSECURED_BG, BG_CARD_ALT, BG_HOVER, BG_INPUT, BORDER_STRONG,
    BORDER_SUBTLE, MULLVAD_FG, PIA_FG, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};
use chrono::Utc;
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use multivpn_core::crypto::short_key_fingerprint;
use multivpn_core::{MullvadAccountState, Provider};

pub fn render_accounts(app: &mut MultiVpnApp, ui: &mut Ui) {
    let avail_w = ui.available_width();
    let content_w = (avail_w - 28.0).clamp(260.0, 520.0);
    let side_pad = ((avail_w - content_w) * 0.5).max(14.0);

    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: side_pad as i8,
            right: side_pad as i8,
            top: 10,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.set_width(content_w);

            // Sub-header
            ui.horizontal(|ui| {
                if back_button(ui).clicked() {
                    app.navigate(Screen::Dashboard);
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Accounts")
                        .size(15.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
            });

            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Sign into multiple Mullvad and PIA accounts and switch seamlessly.",
                )
                .size(11.5)
                .color(TEXT_SECONDARY),
            );
        });

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: side_pad as i8,
                    right: side_pad as i8,
                    top: 2,
                    bottom: 14,
                })
                .show(ui, |ui| {
                    let list_w = content_w;
                    ui.set_width(list_w);

                    render_mullvad_section(app, ui, list_w);
                    ui.add_space(12.0);
                    render_pia_section(app, ui, list_w);
                    ui.add_space(8.0);
                });
        });
}

fn render_mullvad_section(app: &mut MultiVpnApp, ui: &mut Ui, card_w: f32) {
    let mut action_login: Option<String> = None;
    let mut action_kick_pending: Option<String> = None;
    let mut action_cancel_pending = false;
    let mut action_select_idx: Option<usize> = None;
    let mut action_logout: Option<MullvadAccountState> = None;
    let mut action_rotate: Option<MullvadAccountState> = None;
    let mut action_toggle_devices: Option<MullvadAccountState> = None;
    let mut action_kick_device: Option<(MullvadAccountState, String)> = None;

    let inner_w = (card_w - 28.0).max(200.0);
    let hide_ips = app.persisted.settings.hide_ips;

    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);

        ui.horizontal(|ui| {
            provider_badge(ui, Provider::Mullvad);
            ui.label(
                egui::RichText::new("Mullvad VPN")
                    .size(14.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = app.persisted.mullvad_accounts.len();
                if count > 0 {
                    if add_account_pill(ui, app.mv_add_open).clicked() {
                        app.mv_add_open = !app.mv_add_open;
                    }
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("{count} signed in"))
                            .size(11.0)
                            .color(ACCENT_SECURED),
                    );
                } else {
                    ui.label(
                        egui::RichText::new("Signed out")
                            .size(11.0)
                            .color(TEXT_DIM),
                    );
                }
            });
        });

        // Inline MAX_DEVICES_REACHED kick panel
        if let Some(pending) = &app.mv_pending_limit {
            ui.add_space(10.0);
            egui::Frame::new()
                .fill(ACCENT_UNSECURED_BG)
                .stroke(Stroke::new(1.0_f32, ACCENT_UNSECURED.linear_multiply(0.5)))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    let pw = (inner_w - 20.0).max(160.0);
                    ui.set_width(pw);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "Device limit reached ({}/5)",
                                pending.devices.len()
                            ))
                            .size(12.5)
                            .strong()
                            .color(ACCENT_UNSECURED),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if small_text_button(ui, "Cancel", TEXT_SECONDARY).clicked() {
                                action_cancel_pending = true;
                            }
                        });
                    });
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "Account {} is full. Kick a device below to sign in on this machine:",
                            pending.masked_account_number()
                        ))
                        .size(11.0)
                        .color(TEXT_SECONDARY),
                    );
                    ui.add_space(8.0);

                    for dev in &pending.devices {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(16, 17, 23))
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(egui::Margin::symmetric(9, 7))
                            .show(ui, |ui| {
                                ui.set_width((pw - 18.0).max(140.0));
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.label(
                                            egui::RichText::new(&dev.name)
                                                .size(12.0)
                                                .strong()
                                                .color(TEXT_PRIMARY),
                                        );
                                        let created = dev
                                            .created
                                            .map(|c| c.format("%Y-%m-%d").to_string())
                                            .unwrap_or_else(|| "Registered".into());
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{created} · {}",
                                                short_key_fingerprint(&dev.pubkey)
                                            ))
                                            .size(10.0)
                                            .monospace()
                                            .color(TEXT_DIM),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if kick_pill_button(ui, "Kick & Sign In", !app.mv_busy)
                                            .clicked()
                                        {
                                            action_kick_pending = Some(dev.id.clone());
                                        }
                                    });
                                });
                            });
                        ui.add_space(4.0);
                    }
                });
        }

        // Existing logged-in Mullvad accounts list
        if !app.persisted.mullvad_accounts.is_empty() {
            ui.add_space(10.0);
            let active_idx = app.persisted.active_mullvad_idx;
            for (idx, acc) in app.persisted.mullvad_accounts.iter().enumerate() {
                let is_active = idx == active_idx;
                let border_col = if is_active {
                    MULLVAD_FG.linear_multiply(0.55)
                } else {
                    BORDER_SUBTLE
                };
                egui::Frame::new()
                    .fill(Color32::from_rgb(13, 15, 20))
                    .stroke(Stroke::new(1.0_f32, border_col))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        let sub_w = (inner_w - 20.0).max(160.0);
                        ui.set_width(sub_w);

                        ui.horizontal(|ui| {
                            if active_selector_pill(ui, is_active, MULLVAD_FG).clicked()
                                && !is_active
                            {
                                action_select_idx = Some(idx);
                            }
                            ui.label(
                                egui::RichText::new(acc.masked_account_number())
                                    .size(12.0)
                                    .monospace()
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if small_text_button(ui, "Log out", ACCENT_UNSECURED).clicked()
                                    && !app.mv_busy
                                {
                                    action_logout = Some(acc.clone());
                                }
                            });
                        });

                        ui.add_space(6.0);
                        info_row(ui, "Device", &acc.device_name);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Tunnel IP").size(11.5).color(TEXT_DIM));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let ip = acc
                                    .ipv4_address
                                    .split('/')
                                    .next()
                                    .unwrap_or(&acc.ipv4_address);
                                ip_or_dots(ui, ip, hide_ips, 11.5, TEXT_PRIMARY);
                            });
                        });
                        info_row(ui, "WG Key", &short_key_fingerprint(&acc.wg_public_key));
                        if let Some(exp) = acc.account_expiry {
                            let days = exp.signed_duration_since(Utc::now()).num_days();
                            let exp_label = if days >= 0 {
                                format!("{} ({days}d left)", exp.format("%Y-%m-%d"))
                            } else {
                                format!("Expired ({})", exp.format("%Y-%m-%d"))
                            };
                            info_row(ui, "Expires", &exp_label);
                        }

                        ui.add_space(8.0);
                        let devs_open =
                            app.mv_open_devices_for.as_deref() == Some(acc.device_id.as_str());
                        ui.horizontal(|ui| {
                            let half = (sub_w - 8.0) * 0.5;
                            if subtle_button(ui, "Rotate Key", Some(half)).clicked()
                                && !app.mv_busy
                            {
                                action_rotate = Some(acc.clone());
                            }
                            if subtle_button(
                                ui,
                                if devs_open {
                                    "Hide Devices"
                                } else {
                                    "Kick / Devices"
                                },
                                Some(half),
                            )
                            .clicked()
                            {
                                action_toggle_devices = Some(acc.clone());
                            }
                        });

                        if devs_open {
                            ui.add_space(8.0);
                            egui::Frame::new()
                                .fill(BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.set_width((sub_w - 16.0).max(140.0));
                                    if let Some(devs) = app.mv_devices_map.get(&acc.device_id) {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "Registered Devices ({}/5)",
                                                devs.len()
                                            ))
                                            .size(10.5)
                                            .strong()
                                            .color(TEXT_DIM),
                                        );
                                        ui.add_space(4.0);
                                        for dev in devs {
                                            let is_this = dev.id == acc.device_id;
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(if is_this {
                                                        format!("{} (this)", dev.name)
                                                    } else {
                                                        dev.name.clone()
                                                    })
                                                    .size(11.5)
                                                    .color(if is_this {
                                                        MULLVAD_FG
                                                    } else {
                                                        TEXT_PRIMARY
                                                    }),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if !is_this
                                                            && kick_pill_button(ui, "Kick", true)
                                                                .clicked()
                                                        {
                                                            action_kick_device =
                                                                Some((acc.clone(), dev.id.clone()));
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(2.0);
                                        }
                                    } else {
                                        ui.horizontal(|ui| {
                                            ui.spinner();
                                            ui.label(
                                                egui::RichText::new("Loading devices...")
                                                    .size(11.0)
                                                    .color(TEXT_SECONDARY),
                                            );
                                        });
                                    }
                                });
                        }
                    });
                ui.add_space(6.0);
            }
        }

        if app.mv_add_open || app.persisted.mullvad_accounts.is_empty() {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(if app.persisted.mullvad_accounts.is_empty() {
                    "16-digit account number"
                } else {
                    "Add another Mullvad account (16 digits)"
                })
                .size(11.5)
                .color(TEXT_SECONDARY),
            );
            ui.add_space(4.0);

            let enter = styled_text_input(
                ui,
                "mv_account_input",
                &mut app.mv_account_input,
                "1234 5678 9012 3456",
                inner_w,
                true,
            );
            if enter && !app.mv_busy {
                action_login = Some(app.mv_account_input.clone());
            }

            ui.add_space(10.0);
            let btn_label = if app.mv_busy {
                "Signing in & registering device..."
            } else if app.persisted.mullvad_accounts.is_empty() {
                "Sign in to Mullvad"
            } else {
                "Add Mullvad Account"
            };
            if primary_action_button(
                ui,
                btn_label,
                MULLVAD_FG,
                Color32::from_rgb(14, 12, 8),
                !app.mv_busy,
            )
            .clicked()
            {
                action_login = Some(app.mv_account_input.clone());
            }
        }
    });

    if let Some(num) = action_login {
        app.login_mullvad(num);
    }
    if let Some(dev_id) = action_kick_pending {
        app.kick_pending_and_login_mullvad(dev_id);
    }
    if action_cancel_pending {
        app.mv_pending_limit = None;
    }
    if let Some(idx) = action_select_idx {
        app.persisted.active_mullvad_idx = idx;
        app.save_state();
        app.set_notice("Switched active Mullvad account");
    }
    if let Some(acc) = action_logout {
        app.logout_mullvad_account(acc);
    }
    if let Some(acc) = action_rotate {
        app.rotate_mullvad_key(acc);
    }
    if let Some(acc) = action_toggle_devices {
        if app.mv_open_devices_for.as_deref() == Some(acc.device_id.as_str()) {
            app.mv_open_devices_for = None;
        } else {
            app.list_mullvad_devices(acc);
        }
    }
    if let Some((acc, id)) = action_kick_device {
        app.delete_mullvad_device(acc, id);
    }
}

fn render_pia_section(app: &mut MultiVpnApp, ui: &mut Ui, card_w: f32) {
    let mut action_login: Option<(String, String)> = None;
    let mut action_select_idx: Option<usize> = None;
    let mut action_logout_user: Option<String> = None;

    let inner_w = (card_w - 28.0).max(200.0);

    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);

        ui.horizontal(|ui| {
            provider_badge(ui, Provider::Pia);
            ui.label(
                egui::RichText::new("Private Internet Access")
                    .size(14.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = app.persisted.pia_accounts.len();
                if count > 0 {
                    if add_account_pill(ui, app.pia_add_open).clicked() {
                        app.pia_add_open = !app.pia_add_open;
                    }
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("{count} signed in"))
                            .size(11.0)
                            .color(ACCENT_SECURED),
                    );
                } else {
                    ui.label(
                        egui::RichText::new("Signed out")
                            .size(11.0)
                            .color(TEXT_DIM),
                    );
                }
            });
        });

        if !app.persisted.pia_accounts.is_empty() {
            ui.add_space(10.0);
            let active_idx = app.persisted.active_pia_idx;
            for (idx, acc) in app.persisted.pia_accounts.iter().enumerate() {
                let is_active = idx == active_idx;
                let border_col = if is_active {
                    PIA_FG.linear_multiply(0.55)
                } else {
                    BORDER_SUBTLE
                };
                egui::Frame::new()
                    .fill(Color32::from_rgb(13, 15, 20))
                    .stroke(Stroke::new(1.0_f32, border_col))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        let sub_w = (inner_w - 20.0).max(160.0);
                        ui.set_width(sub_w);

                        ui.horizontal(|ui| {
                            if active_selector_pill(ui, is_active, PIA_FG).clicked() && !is_active {
                                action_select_idx = Some(idx);
                            }
                            ui.label(
                                egui::RichText::new(&acc.username)
                                    .size(12.5)
                                    .monospace()
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if small_text_button(ui, "Log out", ACCENT_UNSECURED).clicked()
                                    && !app.pia_busy
                                {
                                    action_logout_user = Some(acc.username.clone());
                                }
                            });
                        });

                        ui.add_space(6.0);
                        if let Some(plan) = &acc.plan {
                            info_row(ui, "Plan", plan);
                        }
                        if let Some(days) = acc.days_remaining {
                            info_row(ui, "Remaining", &format!("{days} days"));
                        }
                        info_row(ui, "WireGuard", "Ephemeral key (auto /addKey)");
                    });
                ui.add_space(6.0);
            }
        }

        if app.pia_add_open || app.persisted.pia_accounts.is_empty() {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(if app.persisted.pia_accounts.is_empty() {
                    "PIA Username"
                } else {
                    "Add another PIA account"
                })
                .size(11.5)
                .color(TEXT_SECONDARY),
            );
            ui.add_space(4.0);

            let _ = styled_text_input(
                ui,
                "pia_user_input",
                &mut app.pia_user_input,
                "p1234567",
                inner_w,
                false,
            );

            ui.add_space(8.0);
            ui.label(
                egui::RichText::new("Password")
                    .size(11.5)
                    .color(TEXT_SECONDARY),
            );
            ui.add_space(4.0);

            let enter = styled_password_input(
                ui,
                "pia_pass_input",
                &mut app.pia_pass_input,
                &mut app.pia_show_pass,
                "Password",
                inner_w,
            );
            if enter && !app.pia_busy {
                action_login = Some((app.pia_user_input.clone(), app.pia_pass_input.clone()));
            }

            ui.add_space(10.0);
            let btn_label = if app.pia_busy {
                "Signing in to PIA..."
            } else if app.persisted.pia_accounts.is_empty() {
                "Sign in to PIA"
            } else {
                "Add PIA Account"
            };
            if primary_action_button(
                ui,
                btn_label,
                PIA_FG,
                Color32::from_rgb(8, 16, 12),
                !app.pia_busy,
            )
            .clicked()
            {
                action_login = Some((app.pia_user_input.clone(), app.pia_pass_input.clone()));
            }
        }
    });

    if let Some((user, pass)) = action_login {
        app.login_pia(user, pass);
    }
    if let Some(idx) = action_select_idx {
        app.persisted.active_pia_idx = idx;
        app.save_state();
        app.set_notice("Switched active PIA account");
    }
    if let Some(user) = action_logout_user {
        app.logout_pia_account(&user);
    }
}

/// Strictly width-constrained, EXACT vertically centered text input.
fn styled_text_input(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut String,
    hint: &str,
    width: f32,
    monospace: bool,
) -> bool {
    let height = 38.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let focus_id = ui.id().with(id_salt);
    let focused = ui.memory(|m| m.has_focus(focus_id));
    let focus_t = ui
        .ctx()
        .animate_bool_with_time(focus_id.with("f"), focused, 0.14);

    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        BG_INPUT,
        Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, focus_t)),
        StrokeKind::Inside,
    );

    let font = if monospace {
        FontId::monospace(13.0)
    } else {
        FontId::new(13.0, FontFamily::Proportional)
    };
    let (_, enter_pressed) =
        add_centered_singleline(ui, rect, 10.0, 10.0, focus_id, value, hint, font, false);
    enter_pressed
}

/// Password input with EXACT same outer dimensions as `styled_text_input`, nesting Show/Hide inside.
fn styled_password_input(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut String,
    show_pass: &mut bool,
    hint: &str,
    width: f32,
) -> bool {
    let height = 38.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let focus_id = ui.id().with(id_salt);
    let focused = ui.memory(|m| m.has_focus(focus_id));
    let focus_t = ui
        .ctx()
        .animate_bool_with_time(focus_id.with("f"), focused, 0.14);

    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        BG_INPUT,
        Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, focus_t)),
        StrokeKind::Inside,
    );

    let toggle_w = 44.0;
    let toggle_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 6.0 - toggle_w * 0.5, rect.center().y),
        Vec2::new(toggle_w, 24.0),
    );

    let (_, enter_pressed) = add_centered_singleline(
        ui,
        rect,
        10.0,
        toggle_w + 14.0,
        focus_id,
        value,
        hint,
        FontId::new(13.0, FontFamily::Proportional),
        !*show_pass,
    );

    let t_resp = ui.interact(
        toggle_rect,
        ui.id().with((id_salt, "toggle")),
        Sense::click(),
    );
    let h = ui
        .ctx()
        .animate_bool_with_time(t_resp.id.with("h"), t_resp.hovered(), 0.12);
    ui.painter().rect(
        toggle_rect,
        CornerRadius::same(6),
        lerp_color(BG_CARD_ALT, BG_HOVER, h),
        Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)),
        StrokeKind::Inside,
    );
    ui.painter().text(
        toggle_rect.center(),
        Align2::CENTER_CENTER,
        if *show_pass { "Hide" } else { "Show" },
        FontId::new(10.5, FontFamily::Proportional),
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h),
    );
    if t_resp.clicked() {
        *show_pass = !*show_pass;
    }

    enter_pressed
}

fn add_account_pill(ui: &mut Ui, open: bool) -> egui::Response {
    let label = if open { "Close" } else { "Add" };
    let w = if open { 46.0 } else { 52.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
        ui.painter().rect(
            rect,
            CornerRadius::same(6),
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)),
            StrokeKind::Inside,
        );
        if !open {
            paint_plus_icon(
                ui.painter(),
                Pos2::new(rect.left() + 11.0, rect.center().y),
                3.6,
                lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h),
            );
            ui.painter().text(
                Pos2::new(rect.left() + 20.0, rect.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::new(10.5, FontFamily::Proportional),
                lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h),
            );
        } else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::new(10.5, FontFamily::Proportional),
                lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h),
            );
        }
    }
    resp
}

fn active_selector_pill(ui: &mut Ui, active: bool, accent: Color32) -> egui::Response {
    let label = if active { "Active" } else { "Use" };
    let w = if active { 48.0 } else { 36.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 19.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
        let bg = if active {
            with_alpha(accent, 36)
        } else {
            lerp_color(BG_CARD_ALT, BG_HOVER, h)
        };
        let border = if active {
            accent.linear_multiply(0.7)
        } else {
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)
        };
        let fg = if active {
            accent
        } else {
            lerp_color(TEXT_DIM, TEXT_PRIMARY, h)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(5),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(9.5, FontFamily::Proportional),
            fg,
        );
    }
    resp
}

fn kick_pill_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let font = FontId::new(10.5, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), ACCENT_UNSECURED);
    let w = (galley.size().x + 16.0).max(46.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 24.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), enabled && resp.hovered(), 0.12);
        let bg = lerp_color(
            Color32::from_rgb(64, 24, 28),
            Color32::from_rgb(176, 52, 56),
            h,
        );
        let fg = if !enabled {
            TEXT_DIM
        } else {
            lerp_color(ACCENT_UNSECURED, Color32::WHITE, h)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(6),
            bg,
            Stroke::new(1.0_f32, ACCENT_UNSECURED.linear_multiply(0.55)),
            StrokeKind::Inside,
        );
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }
    resp
}

fn small_text_button(ui: &mut Ui, label: &str, color: Color32) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), color);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 10.0, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
        if h > 0.01 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(5),
                with_alpha(color, (h * 30.0) as u8),
            );
        }
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, color);
    }
    resp
}

fn info_row(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(11.5).color(TEXT_DIM));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                egui::RichText::new(value)
                    .size(11.5)
                    .monospace()
                    .color(TEXT_PRIMARY),
            );
        });
    });
}
