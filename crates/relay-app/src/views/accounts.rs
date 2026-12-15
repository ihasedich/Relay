use crate::app::{RelayApp, Screen};
use crate::theme::{
    self, add_centered_singleline, card_frame, centered_column, ease_out_quint, ip_or_dots,
    lerp_color, paint_eye_icon, paint_plus_icon, primary_action_button, provider_badge,
    subtle_button, truncate_with_ellipsis, with_alpha, ACCENT_SECURED, ACCENT_UNSECURED,
    ACCENT_UNSECURED_BG, BG_CARD_ALT, BG_HOVER, BG_INPUT, BORDER_STRONG, BORDER_SUBTLE,
    MULLVAD_FG, PIA_FG, PROTON_BG, PROTON_FG, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};
use chrono::Utc;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Layout, Pos2, Rect,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use relay_core::crypto::short_key_fingerprint;
use relay_core::{MullvadAccountState, ProtonAccountState, Provider};

#[derive(Clone)]
struct PendingLimitSnapshot {
    masked: String,
    devices: Vec<(String, String, String)>,
}

const PROVIDERS: [Provider; 3] = [Provider::Mullvad, Provider::Pia, Provider::Proton];

pub fn render_setup(app: &mut RelayApp, ui: &mut Ui) {
    let servers = app.screen == Screen::Locations;
    let accent = app.accent();
    let width = (ui.available_width() - 40.0).min(390.0);
    let height = ui.available_height();
    let art_h = (height - 332.0).clamp(124.0, 220.0);
    let top = ((height - art_h - 320.0) * 0.5).max(0.0);

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(top);
        let (art, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), art_h), Sense::hover());
        let center = art.center();
        let painter = ui.painter();
        theme::Background {
            effects: app.persisted.settings.background_effects,
            accent,
            surface: app.surface_base(),
            connected: false,
            relay_coords: None,
            zoom: 0.0,
        }.paint(painter, art, center, app.persisted.settings.background_style, 1.0, center.y);
        for (radius, alpha) in [(58.0, 44), (44.0, 95)] {
            painter.circle_stroke(center, radius, Stroke::new(1.0_f32, with_alpha(accent, alpha)));
        }
        painter.circle_filled(center, 36.0, lerp_color(BG_CARD_ALT, accent, 0.08));
        theme::paint_shield_icon(painter, center, 39.0, accent, 0.18);

        ui.vertical_centered(|ui| {
            let title = if servers { "Browse servers" } else { "Choose your VPN" };
            ui.label(egui::RichText::new(title).size(26.0).strong().color(TEXT_PRIMARY));
            ui.add_space(7.0);
            let detail = if servers {
                "Sign in to see your provider’s locations."
            } else {
                "Sign in with your existing provider account."
            };
            ui.label(egui::RichText::new(detail).size(13.5).color(TEXT_SECONDARY));
        });
        centered_column(ui, width, 16.0, 0.0, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            for provider in PROVIDERS {
                if theme::provider_button(ui, provider).clicked() {
                    app.account_provider = provider;
                    app.navigate(Screen::Accounts);
                }
            }
        });
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            let status = ui.label(egui::RichText::new("VPN disconnected").size(12.5).color(TEXT_SECONDARY));
            ui.painter().circle_filled(
                status.rect.left_center() - Vec2::new(9.0, 0.0), 3.0, ACCENT_UNSECURED,
            );
        });
    });
}

pub fn render_accounts(app: &mut RelayApp, ui: &mut Ui) {
    let avail_w = ui.available_width();
    let content_w = (avail_w - 28.0).clamp(280.0, 520.0);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            centered_column(ui, content_w, 12.0, 14.0, |ui| {
                render_accounts_content(app, ui, content_w);
            });
        });
}

pub fn render_accounts_content(app: &mut RelayApp, ui: &mut Ui, content_w: f32) {
    if !app.persisted.has_any_account() {
        let selected = app.account_provider;
        ui.push_id(selected, |ui| match selected {
            Provider::Mullvad => render_mullvad_section(app, ui, content_w),
            Provider::Pia => render_pia_section(app, ui, content_w),
            Provider::Proton => render_proton_section(app, ui, content_w),
        });
        ui.add_space(12.0);
        theme::section_heading(ui, "Other providers");
        for provider in PROVIDERS {
            if provider != selected && theme::provider_button(ui, provider).clicked() {
                app.account_provider = provider;
                ui.ctx().request_repaint();
            }
        }
        return;
    }
    render_mullvad_section(app, ui, content_w);
    ui.add_space(10.0);
    render_pia_section(app, ui, content_w);
    ui.add_space(10.0);
    render_proton_section(app, ui, content_w);
    ui.add_space(6.0);
}

fn render_mullvad_section(app: &mut RelayApp, ui: &mut Ui, card_w: f32) {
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
        let prev_sy = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;

        theme::aligned_row(ui, inner_w, 24.0, |ui| {
            provider_badge(ui, Provider::Mullvad);
            ui.label(
                egui::RichText::new("Mullvad")
                    .size(13.5)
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
                    let status = if count == 1 {
                        "Active".to_string()
                    } else {
                        format!("{count} active")
                    };
                    ui.label(
                        egui::RichText::new(status)
                            .size(11.0)
                            .color(ACCENT_SECURED),
                    );
                } else {
                    ui.label(egui::RichText::new("Signed out").size(11.0).color(TEXT_DIM));
                }
            });
        });

        // Inline 5-device limit recovery drawer (smoothly revealed & collapsed)
        let pending_cache_id = ui.id().with("mv_pending_limit_cache");
        if let Some(pending) = &app.mv_pending_limit {
            let snap = PendingLimitSnapshot {
                masked: pending.masked_account_number(),
                devices: pending
                    .devices
                    .iter()
                    .map(|dev| {
                        let created = dev
                            .created
                            .map(|c| c.format("%Y-%m-%d").to_string())
                            .unwrap_or_else(|| "Registered".into());
                        let meta = format!("{created} · {}", short_key_fingerprint(&dev.pubkey));
                        (dev.id.clone(), dev.name.clone(), meta)
                    })
                    .collect(),
            };
            ui.ctx().data_mut(|d| d.insert_temp(pending_cache_id, snap));
        }
        let pending_open = app.mv_pending_limit.is_some();
        let mut pending_rendered = false;
        theme::animated_reveal(
            ui,
            ui.id().with("mv_pending_limit_reveal"),
            pending_open,
            0.22,
            |ui| {
                pending_rendered = true;
                ui.spacing_mut().item_spacing.y = prev_sy;
                let snap: Option<PendingLimitSnapshot> =
                    ui.ctx().data(|d| d.get_temp(pending_cache_id));
                if let Some(snap) = snap {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(ACCENT_UNSECURED_BG)
                        .stroke(Stroke::new(1.0_f32, ACCENT_UNSECURED.linear_multiply(0.5)))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(egui::Margin::same(9))
                        .show(ui, |ui| {
                            let pw = (inner_w - 18.0).max(160.0);
                            ui.set_width(pw);
                            theme::aligned_row(ui, pw, 22.0, |ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Device limit ({}/5) · {}",
                                        snap.devices.len(),
                                        snap.masked
                                    ))
                                    .size(11.5)
                                    .strong()
                                    .color(ACCENT_UNSECURED),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if small_text_button(
                                        ui,
                                        "Cancel",
                                        TEXT_SECONDARY,
                                        pending_open,
                                    )
                                    .clicked()
                                    {
                                        action_cancel_pending = true;
                                    }
                                });
                            });
                            ui.add_space(6.0);

                            for (dev_id, dev_name, dev_meta) in &snap.devices {
                                egui::Frame::new()
                                    .fill(Color32::from_rgb(16, 17, 23))
                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(egui::Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.set_width((pw - 16.0).max(140.0));
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 1.0;
                                                ui.label(
                                                    egui::RichText::new(dev_name)
                                                        .size(11.5)
                                                        .strong()
                                                        .color(TEXT_PRIMARY),
                                                );
                                                ui.label(
                                                    egui::RichText::new(dev_meta)
                                                        .size(10.0)
                                                        .monospace()
                                                        .color(TEXT_DIM),
                                                );
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if kick_pill_button(
                                                        ui,
                                                        "Kick",
                                                        pending_open && !app.mv_busy,
                                                    )
                                                    .clicked()
                                                    {
                                                        action_kick_pending = Some(dev_id.clone());
                                                    }
                                                },
                                            );
                                        });
                                    });
                                ui.add_space(4.0);
                            }
                        });
                }
            },
        );
        if !pending_open && !pending_rendered {
            ui.ctx()
                .data_mut(|d| d.remove::<PendingLimitSnapshot>(pending_cache_id));
        }

        // Logged-in Mullvad accounts
        if !app.persisted.mullvad_accounts.is_empty() {
            ui.add_space(8.0);
            let active_idx = app.persisted.active_mullvad_idx;
            for (idx, acc) in app.persisted.mullvad_accounts.iter().enumerate() {
                if idx > 0 {
                    ui.add_space(6.0);
                }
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
                    .inner_margin(egui::Margin::same(9))
                    .show(ui, |ui| {
                        let sub_w = (inner_w - 18.0).max(160.0);
                        ui.set_width(sub_w);
                        ui.spacing_mut().item_spacing.y = 0.0;

                        theme::aligned_row(ui, sub_w, 24.0, |ui| {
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
                                if small_text_button(
                                    ui,
                                    "Sign out",
                                    ACCENT_UNSECURED,
                                    !app.mv_busy,
                                )
                                .clicked()
                                {
                                    action_logout = Some(acc.clone());
                                }
                            });
                        });

                        ui.add_space(5.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            info_row(ui, "Device", &acc.device_name);
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("IP").size(11.0).color(TEXT_DIM));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let ip = acc
                                        .ipv4_address
                                        .split('/')
                                        .next()
                                        .unwrap_or(&acc.ipv4_address);
                                    ip_or_dots(ui, ip, hide_ips, 11.0, TEXT_PRIMARY);
                                });
                            });
                            info_row(ui, "Key", &short_key_fingerprint(&acc.wg_public_key));
                            if let Some(exp) = acc.account_expiry {
                                let days = exp.signed_duration_since(Utc::now()).num_days();
                                let exp_label = if days >= 0 {
                                    format!("{} ({days}d)", exp.format("%Y-%m-%d"))
                                } else {
                                    format!("Expired ({})", exp.format("%Y-%m-%d"))
                                };
                                info_row(ui, "Expires", &exp_label);
                            }
                        });

                        ui.add_space(6.0);
                        let devs_open =
                            app.mv_open_devices_for.as_deref() == Some(acc.device_id.as_str());
                        ui.horizontal(|ui| {
                            let half = (sub_w - 8.0) * 0.5;
                            if subtle_button(ui, "Rotate", Some(half)).clicked() && !app.mv_busy {
                                action_rotate = Some(acc.clone());
                            }
                            if subtle_button(
                                ui,
                                if devs_open { "Hide" } else { "Devices" },
                                Some(half),
                            )
                            .clicked()
                            {
                                action_toggle_devices = Some(acc.clone());
                            }
                        });

                        theme::animated_reveal(
                            ui,
                            ui.id().with(("mv_devices_reveal", &acc.device_id)),
                            devs_open,
                            0.22,
                            |ui| {
                                ui.spacing_mut().item_spacing.y = prev_sy;
                                ui.add_space(6.0);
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
                                                    "Devices ({}/5)",
                                                    devs.len()
                                                ))
                                                .size(10.5)
                                                .strong()
                                                .color(TEXT_DIM),
                                            );
                                            ui.add_space(4.0);
                                            for dev in devs {
                                                let is_this = dev.id == acc.device_id;
                                                theme::aligned_row(ui, (sub_w - 16.0).max(140.0), 24.0, |ui| {
                                                    ui.label(
                                                        egui::RichText::new(if is_this {
                                                            format!("{} (this)", dev.name)
                                                        } else {
                                                            dev.name.clone()
                                                        })
                                                        .size(11.0)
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
                                                                && kick_pill_button(
                                                                    ui,
                                                                    "Kick",
                                                                    devs_open,
                                                                )
                                                                .clicked()
                                                            {
                                                                action_kick_device = Some((
                                                                    acc.clone(),
                                                                    dev.id.clone(),
                                                                ));
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.add_space(2.0);
                                            }
                                        } else {
                                            ui.horizontal(|ui| {
                                                if ui.style().animation_time > 0.0 {
                                                    ui.spinner();
                                                }
                                                ui.label(
                                                    egui::RichText::new("Loading...")
                                                        .size(11.0)
                                                        .color(TEXT_SECONDARY),
                                                );
                                            });
                                        }
                                    });
                            },
                        );
                    });
            }
        }

        let show_mv_add = app.mv_add_open || app.persisted.mullvad_accounts.is_empty();
        theme::animated_reveal(
            ui,
            ui.id().with("mv_add_reveal"),
            show_mv_add,
            0.22,
            |ui| {
                ui.spacing_mut().item_spacing.y = prev_sy;
                ui.add_space(8.0);
                let enter = styled_text_input(
                    ui,
                    "mv_account_input",
                    &mut app.mv_account_input,
                    "16-digit account number",
                    inner_w,
                    true,
                );
                if enter && !app.mv_busy {
                    action_login = Some(app.mv_account_input.clone());
                }

                ui.add_space(8.0);
                let btn_label = if app.mv_busy {
                    "Signing in..."
                } else if app.persisted.mullvad_accounts.is_empty() {
                    "Sign in"
                } else {
                    "Add"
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
            },
        );
        ui.spacing_mut().item_spacing.y = prev_sy;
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
        app.set_notice("Switched Mullvad account");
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

fn render_pia_section(app: &mut RelayApp, ui: &mut Ui, card_w: f32) {
    let mut action_login: Option<(String, String)> = None;
    let mut action_select_idx: Option<usize> = None;
    let mut action_logout_user: Option<String> = None;

    let inner_w = (card_w - 28.0).max(200.0);

    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);
        let prev_sy = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;

        theme::aligned_row(ui, inner_w, 24.0, |ui| {
            provider_badge(ui, Provider::Pia);
            ui.label(
                egui::RichText::new("PIA")
                    .size(13.5)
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
                    let status = if count == 1 {
                        "Active".to_string()
                    } else {
                        format!("{count} active")
                    };
                    ui.label(
                        egui::RichText::new(status)
                            .size(11.0)
                            .color(ACCENT_SECURED),
                    );
                } else {
                    ui.label(egui::RichText::new("Signed out").size(11.0).color(TEXT_DIM));
                }
            });
        });

        if !app.persisted.pia_accounts.is_empty() {
            ui.add_space(8.0);
            let active_idx = app.persisted.active_pia_idx;
            for (idx, acc) in app.persisted.pia_accounts.iter().enumerate() {
                if idx > 0 {
                    ui.add_space(6.0);
                }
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
                    .inner_margin(egui::Margin::same(9))
                    .show(ui, |ui| {
                        let sub_w = (inner_w - 18.0).max(160.0);
                        ui.set_width(sub_w);

                        theme::aligned_row(ui, sub_w, 24.0, |ui| {
                            if active_selector_pill(ui, is_active, PIA_FG).clicked() && !is_active
                            {
                                action_select_idx = Some(idx);
                            }
                            ui.label(
                                egui::RichText::new(&acc.username)
                                    .size(12.0)
                                    .monospace()
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if small_text_button(
                                    ui,
                                    "Sign out",
                                    ACCENT_UNSECURED,
                                    !app.pia_busy,
                                )
                                .clicked()
                                {
                                    action_logout_user = Some(acc.username.clone());
                                }
                            });
                        });

                        if acc.plan.is_some() || acc.days_remaining.is_some() {
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                if let Some(plan) = &acc.plan {
                                    info_row(ui, "Plan", plan);
                                }
                                if let Some(days) = acc.days_remaining {
                                    info_row(ui, "Remaining", &format!("{days}d"));
                                }
                            });
                        }
                    });
            }
        }

        let show_pia_add = app.pia_add_open || app.persisted.pia_accounts.is_empty();
        theme::animated_reveal(
            ui,
            ui.id().with("pia_add_reveal"),
            show_pia_add,
            0.22,
            |ui| {
                ui.spacing_mut().item_spacing.y = prev_sy;
                ui.add_space(8.0);
                let _ = styled_text_input(
                    ui,
                    "pia_user_input",
                    &mut app.pia_user_input,
                    "PIA username (p1234567)",
                    inner_w,
                    false,
                );

                ui.add_space(6.0);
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

                ui.add_space(8.0);
                let btn_label = if app.pia_busy {
                    "Signing in..."
                } else if app.persisted.pia_accounts.is_empty() {
                    "Sign in"
                } else {
                    "Add"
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
            },
        );
        ui.spacing_mut().item_spacing.y = prev_sy;
    });

    if let Some((user, pass)) = action_login {
        app.login_pia(user, pass);
    }
    if let Some(idx) = action_select_idx {
        app.persisted.active_pia_idx = idx;
        app.save_state();
        app.set_notice("Switched PIA account");
    }
    if let Some(user) = action_logout_user {
        app.logout_pia_account(&user);
    }
}

fn render_proton_section(app: &mut RelayApp, ui: &mut Ui, card_w: f32) {
    let mut action_login: Option<(String, String)> = None;
    let mut action_submit_2fa: Option<String> = None;
    let mut action_cancel_2fa = false;
    let mut action_select_idx: Option<usize> = None;
    let mut action_logout: Option<ProtonAccountState> = None;

    let inner_w = (card_w - 28.0).max(200.0);

    card_frame().show(ui, |ui| {
        ui.set_width(inner_w);
        let prev_sy = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;

        theme::aligned_row(ui, inner_w, 24.0, |ui| {
            provider_badge(ui, Provider::Proton);
            ui.label(
                egui::RichText::new("Proton VPN")
                    .size(13.5)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let count = app.persisted.proton_accounts.len();
                if count > 0 {
                    let add_open = app.proton_add_open || app.proton_pending_2fa.is_some();
                    if add_account_pill(ui, add_open).clicked() {
                        if app.proton_pending_2fa.is_some() {
                            action_cancel_2fa = true;
                            app.proton_add_open = false;
                        } else {
                            app.proton_add_open = !app.proton_add_open;
                        }
                    }
                    ui.add_space(6.0);
                    let status = if count == 1 {
                        "Active".to_string()
                    } else {
                        format!("{count} active")
                    };
                    ui.label(
                        egui::RichText::new(status)
                            .size(11.0)
                            .color(ACCENT_SECURED),
                    );
                } else if app.proton_pending_2fa.is_some() {
                    ui.label(
                        egui::RichText::new("2FA required")
                            .size(11.0)
                            .color(PROTON_FG),
                    );
                } else {
                    ui.label(egui::RichText::new("Signed out").size(11.0).color(TEXT_DIM));
                }
            });
        });

        // Logged-in Proton VPN accounts
        if !app.persisted.proton_accounts.is_empty() {
            ui.add_space(8.0);
            let active_idx = app.persisted.active_proton_idx;
            for (idx, acc) in app.persisted.proton_accounts.iter().enumerate() {
                if idx > 0 {
                    ui.add_space(6.0);
                }
                let is_active = idx == active_idx;
                let border_col = if is_active {
                    PROTON_FG.linear_multiply(0.55)
                } else {
                    BORDER_SUBTLE
                };
                egui::Frame::new()
                    .fill(Color32::from_rgb(13, 15, 20))
                    .stroke(Stroke::new(1.0_f32, border_col))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::same(9))
                    .show(ui, |ui| {
                        let sub_w = (inner_w - 18.0).max(160.0);
                        ui.set_width(sub_w);

                        let plan_tag = acc
                            .plan_title
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty());

                        theme::aligned_row(ui, sub_w, 24.0, |ui| {
                            if active_selector_pill(ui, is_active, PROTON_FG).clicked()
                                && !is_active
                            {
                                action_select_idx = Some(idx);
                            }

                            let plan_w = plan_tag
                                .map(|p| {
                                    ui.painter()
                                        .layout_no_wrap(
                                            p.to_string(),
                                            FontId::new(9.5, FontFamily::Proportional),
                                            PROTON_FG,
                                        )
                                        .size()
                                        .x
                                        + 18.0
                                })
                                .unwrap_or(0.0);
                            let reserved_w = (if is_active { 46.0 } else { 36.0 }) + 72.0 + plan_w;
                            let user_font = FontId::new(12.0, FontFamily::Proportional);
                            let display_user = truncate_with_ellipsis(
                                ui.painter(),
                                &acc.username,
                                &user_font,
                                (sub_w - reserved_w).max(60.0),
                            );
                            let user_resp = ui.label(
                                egui::RichText::new(&display_user)
                                    .size(12.0)
                                    .strong()
                                    .color(TEXT_PRIMARY),
                            );
                            if display_user != acc.username {
                                user_resp.on_hover_text(&acc.username);
                            }

                            if let Some(plan) = plan_tag {
                                plan_badge(ui, plan, PROTON_FG, PROTON_BG);
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if small_text_button(
                                    ui,
                                    "Sign out",
                                    ACCENT_UNSECURED,
                                    !app.proton_busy,
                                )
                                .clicked()
                                {
                                    action_logout = Some(acc.clone());
                                }
                            });
                        });
                    });
            }
        }

        // 2FA TOTP step (smoothly animated in/out)
        let pending_2fa = app.proton_pending_2fa.is_some();
        theme::animated_reveal(
            ui,
            ui.id().with("proton_2fa_reveal"),
            pending_2fa,
            0.22,
            |ui| {
                ui.spacing_mut().item_spacing.y = prev_sy;
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(PROTON_BG)
                    .stroke(Stroke::new(1.0_f32, PROTON_FG.linear_multiply(0.5)))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(egui::Margin::same(9))
                    .show(ui, |ui| {
                        let pw = (inner_w - 18.0).max(160.0);
                        ui.set_width(pw);

                        theme::aligned_row(ui, pw, 22.0, |ui| {
                            ui.label(
                                egui::RichText::new("2FA code")
                                    .size(11.5)
                                    .strong()
                                    .color(PROTON_FG),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if small_text_button(ui, "Cancel", TEXT_SECONDARY, pending_2fa)
                                    .clicked()
                                {
                                    action_cancel_2fa = true;
                                }
                            });
                        });

                        ui.add_space(6.0);
                        let enter = styled_text_input(
                            ui,
                            "proton_2fa_input",
                            &mut app.proton_2fa_input,
                            "000000",
                            pw,
                            true,
                        );
                        let trimmed = app.proton_2fa_input.trim();
                        let can_verify = pending_2fa && !app.proton_busy && !trimmed.is_empty();
                        if enter && can_verify {
                            action_submit_2fa = Some(trimmed.to_string());
                        }

                        ui.add_space(6.0);
                        let verify_label = if app.proton_busy {
                            "Verifying..."
                        } else {
                            "Verify"
                        };
                        if primary_action_button(
                            ui,
                            verify_label,
                            PROTON_FG,
                            theme::contrast_text_on(PROTON_FG),
                            can_verify,
                        )
                        .clicked()
                        {
                            action_submit_2fa = Some(trimmed.to_string());
                        }
                    });
            },
        );

        // Add Proton account form (smoothly animated in/out)
        let show_proton_add =
            (app.proton_add_open || app.persisted.proton_accounts.is_empty()) && !pending_2fa;
        theme::animated_reveal(
            ui,
            ui.id().with("proton_add_reveal"),
            show_proton_add,
            0.22,
            |ui| {
                ui.spacing_mut().item_spacing.y = prev_sy;
                ui.add_space(8.0);
                let _ = styled_text_input(
                    ui,
                    "proton_user_input",
                    &mut app.proton_user_input,
                    "Proton email or username",
                    inner_w,
                    false,
                );

                ui.add_space(6.0);
                let enter = styled_password_input(
                    ui,
                    "proton_pass_input",
                    &mut app.proton_pass_input,
                    &mut app.proton_show_pass,
                    "Password",
                    inner_w,
                );
                if enter && !app.proton_busy {
                    action_login = Some((
                        app.proton_user_input.clone(),
                        app.proton_pass_input.clone(),
                    ));
                }

                ui.add_space(8.0);
                let btn_label = if app.proton_busy {
                    "Signing in..."
                } else if app.persisted.proton_accounts.is_empty() {
                    "Sign in"
                } else {
                    "Add"
                };
                if primary_action_button(
                    ui,
                    btn_label,
                    PROTON_FG,
                    theme::contrast_text_on(PROTON_FG),
                    !app.proton_busy,
                )
                .clicked()
                {
                    action_login = Some((
                        app.proton_user_input.clone(),
                        app.proton_pass_input.clone(),
                    ));
                }
            },
        );
        ui.spacing_mut().item_spacing.y = prev_sy;
    });

    if let Some((user, pass)) = action_login {
        app.login_proton(user, pass);
    }
    if let Some(code) = action_submit_2fa {
        app.submit_proton_2fa(code);
    }
    if action_cancel_2fa {
        app.proton_pending_2fa = None;
        app.proton_2fa_input.clear();
    }
    if let Some(idx) = action_select_idx {
        app.persisted.active_proton_idx = idx;
        app.save_state();
        app.set_notice("Switched Proton VPN account");
    }
    if let Some(acc) = action_logout {
        app.logout_proton_account(acc);
    }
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

fn styled_text_input(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut String,
    hint: &str,
    width: f32,
    monospace: bool,
) -> bool {
    let height = 36.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let focus_id = ui.id().with(id_salt);
    let focused = ui.memory(|m| m.has_focus(focus_id));
    let focus_t = ease_out_quint(ui.ctx().animate_bool_with_time(
        focus_id.with("f"),
        focused,
        0.14,
    ));

    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        BG_INPUT,
        Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, focus_t)),
        StrokeKind::Inside,
    );

    let font = if monospace {
        FontId::monospace(12.5)
    } else {
        FontId::new(12.5, FontFamily::Proportional)
    };
    let (_, enter_pressed) =
        add_centered_singleline(ui, rect, 10.0, 10.0, focus_id, value, hint, font, false);
    enter_pressed
}

fn styled_password_input(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut String,
    show_pass: &mut bool,
    hint: &str,
    width: f32,
) -> bool {
    let height = 36.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let focus_id = ui.id().with(id_salt);
    let focused = ui.memory(|m| m.has_focus(focus_id));
    let focus_t = ease_out_quint(ui.ctx().animate_bool_with_time(
        focus_id.with("f"),
        focused,
        0.14,
    ));

    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        BG_INPUT,
        Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, focus_t)),
        StrokeKind::Inside,
    );

    let toggle_w = 28.0;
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
        FontId::new(12.5, FontFamily::Proportional),
        !*show_pass,
    );

    let t_resp = ui
        .interact(
            toggle_rect,
            ui.id().with((id_salt, "toggle")),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let (h, p) = hover_press(
        ui,
        t_resp.id,
        t_resp.hovered(),
        t_resp.is_pointer_button_down_on(),
    );
    let draw_rect =
        Rect::from_center_size(toggle_rect.center(), toggle_rect.size() * (1.0 - 0.04 * p));
    ui.painter().rect(
        draw_rect,
        CornerRadius::same(6),
        lerp_color(BG_CARD_ALT, BG_HOVER, h),
        Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)),
        StrokeKind::Inside,
    );
    paint_eye_icon(
        ui.painter(),
        draw_rect.center(),
        5.8,
        !*show_pass,
        lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h),
    );
    let clicked = t_resp
        .on_hover_text(if *show_pass {
            "Hide password"
        } else {
            "Show password"
        })
        .clicked();
    if clicked {
        *show_pass = !*show_pass;
    }

    enter_pressed
}

fn plan_badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::new(9.5, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), fg);
    let w = (galley.size().x + 12.0).max(28.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 18.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(5),
            bg,
            Stroke::new(1.0_f32, fg.linear_multiply(0.45)),
            StrokeKind::Inside,
        );
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }
}

fn add_account_pill(ui: &mut Ui, open: bool) -> egui::Response {
    let label = if open { "Cancel" } else { "Add" };
    let font = FontId::new(10.5, FontFamily::Proportional);
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY)
        .size()
        .x;
    let w = if open {
        (text_w + 16.0).max(52.0)
    } else {
        (text_w + 26.0).max(52.0)
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let (h, p) = hover_press(ui, resp.id, resp.hovered(), resp.is_pointer_button_down_on());
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        let fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h);
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(6),
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)),
            StrokeKind::Inside,
        );
        if !open {
            paint_plus_icon(
                ui.painter(),
                Pos2::new(draw_rect.left() + 11.0, draw_rect.center().y),
                3.6,
                fg,
            );
            ui.painter().text(
                Pos2::new(draw_rect.left() + 20.0, draw_rect.center().y),
                Align2::LEFT_CENTER,
                label,
                font,
                fg,
            );
        } else {
            ui.painter()
                .text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn active_selector_pill(ui: &mut Ui, active: bool, accent: Color32) -> egui::Response {
    let label = if active { "Active" } else { "Use" };
    let w = if active { 46.0 } else { 36.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 19.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let (h, p) = hover_press(ui, resp.id, resp.hovered(), resp.is_pointer_button_down_on());
        let a = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("a"), active, 0.14),
        );
        let bg = lerp_color(
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            with_alpha(accent, 36),
            a,
        );
        let border = lerp_color(
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, h),
            accent.linear_multiply(0.7),
            a,
        );
        let fg = lerp_color(lerp_color(TEXT_DIM, TEXT_PRIMARY, h), accent, a);
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(5),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            draw_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(9.5, FontFamily::Proportional),
            fg,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn kick_pill_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    let font = FontId::new(10.5, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), ACCENT_UNSECURED);
    let w = (galley.size().x + 16.0).max(46.0);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 23.0),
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
            Color32::from_rgb(64, 24, 28),
            Color32::from_rgb(176, 52, 56),
            h,
        );
        let fg = if !enabled {
            TEXT_DIM
        } else {
            lerp_color(ACCENT_UNSECURED, Color32::WHITE, h)
        };
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * p));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(6),
            bg,
            Stroke::new(1.0_f32, ACCENT_UNSECURED.linear_multiply(0.55)),
            StrokeKind::Inside,
        );
        ui.painter()
            .text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn small_text_button(
    ui: &mut Ui,
    label: &str,
    color: Color32,
    enabled: bool,
) -> egui::Response {
    let font = FontId::new(11.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), color);
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(galley.size().x + 10.0, 22.0),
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
        if h > 0.01 {
            ui.painter().rect_filled(
                draw_rect,
                CornerRadius::same(5),
                with_alpha(color, (h * 30.0) as u8),
            );
        }
        ui.painter().text(
            draw_rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if enabled { color } else { TEXT_DIM },
        );
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn info_row(ui: &mut Ui, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(11.0).color(TEXT_DIM));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                egui::RichText::new(value)
                    .size(11.0)
                    .monospace()
                    .color(TEXT_PRIMARY),
            );
        });
    });
}
