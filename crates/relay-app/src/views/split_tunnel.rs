use crate::app::RelayApp;
use crate::theme::{
    add_centered_singleline, card_frame, centered_column, lerp_color, paint_close_icon,
    paint_plus_icon, paint_refresh_icon, paint_search_icon, section_heading,
    toggle_switch_colored, truncate_with_ellipsis, with_alpha, ACCENT_SECURED, ACCENT_UNSECURED,
    BG_CARD, BG_CARD_ALT, BG_HOVER, BG_INPUT, BORDER_STRONG, BORDER_SUBTLE, TEXT_DIM,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use relay_core::ExcludedApp;

pub fn render_split_tunnel(app: &mut RelayApp, ui: &mut Ui) {
    let mut split_changed = false;
    let mut launch_app: Option<ExcludedApp> = None;

    let avail_w = ui.available_width();
    let content_w = (avail_w - 28.0).clamp(260.0, 560.0);
    let accent = app.accent();

    // Compact top control bar: title + master toggle + refresh
    centered_column(ui, content_w, 10.0, 6.0, |ui| {
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(12, 7))
            .show(ui, |ui| {
                let bar_w = (content_w - 24.0).max(180.0);
                ui.set_width(bar_w);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Split tunneling")
                            .size(14.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let (r_rect, r_resp) =
                            ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
                        if ui.is_rect_visible(r_rect) {
                            let h = ui.ctx().animate_bool_with_time(
                                r_resp.id.with("h"),
                                r_resp.hovered(),
                                0.14,
                            );
                            ui.painter().rect(
                                r_rect,
                                CornerRadius::same(7),
                                lerp_color(BG_CARD_ALT, BG_HOVER, h),
                                Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)),
                                StrokeKind::Inside,
                            );
                            paint_refresh_icon(
                                ui.painter(),
                                r_rect.center(),
                                5.8,
                                h * 0.5,
                                lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h),
                            );
                        }
                        if r_resp.on_hover_text("Rescan apps").clicked() {
                            app.rescan_apps();
                        }

                        if toggle_switch_colored(
                            ui,
                            &mut app.persisted.settings.split_tunnel_enabled,
                            accent,
                        )
                        .changed()
                        {
                            split_changed = true;
                        }
                    });
                });
            });
    });

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            centered_column(ui, content_w, 4.0, 14.0, |ui| {
                let inner_w = (content_w - 28.0).max(180.0);

                // 1. Bypassed Apps Card (only shown when non-empty)
                if !app.persisted.settings.excluded_apps.is_empty() {
                    card_frame().show(ui, |ui| {
                        ui.set_width(inner_w);
                        section_heading(
                            ui,
                            &format!(
                                "Bypassed apps ({})",
                                app.persisted.settings.excluded_apps.len()
                            ),
                        );
                        ui.add_space(6.0);

                        let count = app.persisted.settings.excluded_apps.len();
                        let mut remove_idx: Option<usize> = None;
                        for (idx, entry) in
                            app.persisted.settings.excluded_apps.iter_mut().enumerate()
                        {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 36.0), Sense::hover());

                            if ui.is_rect_visible(rect) {
                                ui.painter().rect(
                                    rect,
                                    CornerRadius::same(8),
                                    Color32::from_rgb(13, 15, 21),
                                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                                    StrokeKind::Inside,
                                );

                                let controls_w = 136.0;
                                let text_x = rect.left() + 10.0;
                                let max_w = (rect.right() - controls_w - text_x - 6.0).max(40.0);
                                let name_col = if entry.enabled {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_DIM
                                };
                                let name_font = FontId::new(12.0, FontFamily::Proportional);
                                let trunc_name = truncate_with_ellipsis(
                                    ui.painter(),
                                    &entry.name,
                                    &name_font,
                                    max_w,
                                );

                                if entry.name.eq_ignore_ascii_case(&entry.binary_name) {
                                    ui.painter().text(
                                        Pos2::new(text_x, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        trunc_name,
                                        name_font,
                                        name_col,
                                    );
                                } else {
                                    ui.painter().text(
                                        Pos2::new(text_x, rect.center().y - 5.5),
                                        Align2::LEFT_CENTER,
                                        trunc_name,
                                        name_font,
                                        name_col,
                                    );
                                    let bin_font = FontId::monospace(9.5);
                                    let trunc_bin = truncate_with_ellipsis(
                                        ui.painter(),
                                        &entry.binary_name,
                                        &bin_font,
                                        max_w,
                                    );
                                    ui.painter().text(
                                        Pos2::new(text_x, rect.center().y + 6.5),
                                        Align2::LEFT_CENTER,
                                        trunc_bin,
                                        bin_font,
                                        TEXT_DIM,
                                    );
                                }
                            }

                            let ctrl_rect = Rect::from_min_max(
                                Pos2::new((rect.right() - 138.0).max(rect.left()), rect.top()),
                                Pos2::new(rect.right() - 8.0, rect.bottom()),
                            );
                            ui.allocate_new_ui(
                                egui::UiBuilder::new()
                                    .max_rect(ctrl_rect)
                                    .layout(Layout::right_to_left(Align::Center)),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if remove_x_button(ui, ("rm_app", idx)).clicked() {
                                        remove_idx = Some(idx);
                                    }
                                    if toggle_switch_colored(ui, &mut entry.enabled, accent)
                                        .changed()
                                    {
                                        split_changed = true;
                                    }
                                    if small_pill_btn(ui, "Launch", accent, ("launch_app", idx))
                                        .on_hover_text("Launch outside VPN")
                                        .clicked()
                                    {
                                        launch_app = Some(entry.clone());
                                    }
                                },
                            );

                            if idx + 1 < count {
                                ui.add_space(4.0);
                            }
                        }

                        if let Some(idx) = remove_idx {
                            app.persisted.settings.excluded_apps.remove(idx);
                            split_changed = true;
                        }
                    });

                    ui.add_space(10.0);
                }

                // 2. Add App Card
                card_frame().show(ui, |ui| {
                    ui.set_width(inner_w);
                    section_heading(ui, "Add app");
                    ui.add_space(6.0);

                    render_inline_search(
                        ui,
                        "split_app_search",
                        &mut app.split_search_query,
                        "Search apps...",
                        inner_w,
                    );
                    ui.add_space(8.0);

                    let q = app.split_search_query.trim().to_ascii_lowercase();
                    let mut to_add: Option<ExcludedApp> = None;
                    let mut to_remove_bin: Option<String> = None;

                    egui::ScrollArea::vertical()
                        .id_salt("installed_apps_scroll")
                        .max_height(210.0)
                        .show(ui, |ui| {
                            let sw = (inner_w - 6.0).max(160.0);
                            ui.set_width(sw);
                            let mut shown = 0usize;
                            for inst in &app.installed_apps {
                                if !q.is_empty()
                                    && !inst.name.to_ascii_lowercase().contains(&q)
                                    && !inst.binary_name.to_ascii_lowercase().contains(&q)
                                {
                                    continue;
                                }
                                shown += 1;
                                let is_added = app.persisted.settings.excluded_apps.iter().any(
                                    |a| a.binary_name.eq_ignore_ascii_case(&inst.binary_name),
                                );

                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::new(sw, 34.0), Sense::hover());
                                let btn_w = if is_added { 62.0 } else { 54.0 };
                                let btn_rect = Rect::from_center_size(
                                    Pos2::new(rect.right() - btn_w * 0.5 - 4.0, rect.center().y),
                                    Vec2::new(btn_w, 22.0),
                                );
                                let resp = ui.interact(
                                    btn_rect,
                                    ui.id().with(("pick_app", &inst.binary_name)),
                                    Sense::click(),
                                );

                                if ui.is_rect_visible(rect) {
                                    let h = ui.ctx().animate_bool_with_time(
                                        resp.id.with("h"),
                                        resp.hovered(),
                                        0.12,
                                    );
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(7),
                                        Color32::from_rgb(13, 15, 21),
                                    );

                                    let mut text_x = rect.left() + 9.0;
                                    if inst.is_running {
                                        ui.painter().circle_filled(
                                            Pos2::new(text_x + 3.0, rect.center().y),
                                            3.0,
                                            ACCENT_SECURED,
                                        );
                                        text_x += 11.0;
                                    }

                                    let max_w = (btn_rect.left() - text_x - 8.0).max(40.0);
                                    let name_font = FontId::new(11.8, FontFamily::Proportional);
                                    let trunc_name = truncate_with_ellipsis(
                                        ui.painter(),
                                        &inst.name,
                                        &name_font,
                                        max_w,
                                    );
                                    ui.painter().text(
                                        Pos2::new(text_x, rect.center().y - 5.5),
                                        Align2::LEFT_CENTER,
                                        trunc_name,
                                        name_font,
                                        TEXT_PRIMARY,
                                    );
                                    let bin_font = FontId::monospace(9.5);
                                    let trunc_bin = truncate_with_ellipsis(
                                        ui.painter(),
                                        &inst.binary_name,
                                        &bin_font,
                                        max_w,
                                    );
                                    ui.painter().text(
                                        Pos2::new(text_x, rect.center().y + 6.5),
                                        Align2::LEFT_CENTER,
                                        trunc_bin,
                                        bin_font,
                                        TEXT_DIM,
                                    );

                                    let bg = if is_added {
                                        with_alpha(accent, 34)
                                    } else {
                                        lerp_color(BG_CARD_ALT, BG_HOVER, h)
                                    };
                                    let border = if is_added {
                                        accent.linear_multiply(0.65)
                                    } else {
                                        lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)
                                    };
                                    let fg = if is_added { accent } else { TEXT_PRIMARY };
                                    ui.painter().rect(
                                        btn_rect,
                                        CornerRadius::same(6),
                                        bg,
                                        Stroke::new(1.0_f32, border),
                                        StrokeKind::Inside,
                                    );
                                    ui.painter().text(
                                        btn_rect.center(),
                                        Align2::CENTER_CENTER,
                                        if is_added { "Added" } else { "+ Add" },
                                        FontId::new(10.5, FontFamily::Proportional),
                                        fg,
                                    );
                                }

                                if resp.clicked() {
                                    if is_added {
                                        to_remove_bin = Some(inst.binary_name.clone());
                                    } else {
                                        to_add = Some(ExcludedApp {
                                            name: inst.name.clone(),
                                            binary_name: inst.binary_name.clone(),
                                            exec: inst.exec.clone(),
                                            enabled: true,
                                        });
                                    }
                                }
                                ui.add_space(4.0);
                            }
                            if shown == 0 {
                                ui.label(
                                    egui::RichText::new("No matching apps")
                                        .size(11.5)
                                        .color(TEXT_DIM),
                                );
                            }
                        });

                    if let Some(new_app) = to_add {
                        app.persisted.settings.excluded_apps.push(new_app);
                        if !app.persisted.settings.split_tunnel_enabled {
                            app.persisted.settings.split_tunnel_enabled = true;
                        }
                        split_changed = true;
                    }
                    if let Some(bin) = to_remove_bin {
                        app.persisted
                            .settings
                            .excluded_apps
                            .retain(|a| !a.binary_name.eq_ignore_ascii_case(&bin));
                        split_changed = true;
                    }

                    // Inline custom binary row
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let add_w = 54.0;
                        let input_w = (inner_w - add_w - 6.0).max(120.0);
                        let enter = render_compact_input(
                            ui,
                            "split_custom_bin",
                            &mut app.split_custom_bin_input,
                            "Custom binary...",
                            input_w,
                        );
                        let add_click = add_plus_button(ui, add_w, "Add", "add_bin_btn");
                        if (enter || add_click)
                            && !app.split_custom_bin_input.trim().is_empty()
                        {
                            let bin = app.split_custom_bin_input.trim().to_string();
                            if !app
                                .persisted
                                .settings
                                .excluded_apps
                                .iter()
                                .any(|a| a.binary_name.eq_ignore_ascii_case(&bin))
                            {
                                app.persisted.settings.excluded_apps.push(ExcludedApp {
                                    name: bin.clone(),
                                    binary_name: bin.clone(),
                                    exec: bin,
                                    enabled: true,
                                });
                                app.persisted.settings.split_tunnel_enabled = true;
                                split_changed = true;
                            }
                            app.split_custom_bin_input.clear();
                        }
                    });
                });

                ui.add_space(10.0);

                // 3. Bypassed IPs Card
                card_frame().show(ui, |ui| {
                    ui.set_width(inner_w);
                    section_heading(ui, "Bypassed IPs");
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        let add_w = 54.0;
                        let input_w = (inner_w - add_w - 6.0).max(120.0);
                        let enter = render_compact_input(
                            ui,
                            "split_ip_input",
                            &mut app.split_ip_input,
                            "1.1.1.1 or 192.168.1.0/24",
                            input_w,
                        );
                        let clicked = add_plus_button(ui, add_w, "Add", "add_ip_btn");
                        if (enter || clicked) && !app.split_ip_input.trim().is_empty() {
                            let val = app.split_ip_input.trim().to_string();
                            if is_valid_ip_or_cidr(&val) {
                                if !app.persisted.settings.excluded_ips.contains(&val) {
                                    app.persisted.settings.excluded_ips.push(val);
                                    app.persisted.settings.split_tunnel_enabled = true;
                                    split_changed = true;
                                }
                                app.split_ip_input.clear();
                            } else {
                                app.set_error("Invalid IP or CIDR (e.g. 1.1.1.1 or 192.168.1.0/24)");
                            }
                        }
                    });

                    if !app.persisted.settings.excluded_ips.is_empty() {
                        ui.add_space(8.0);
                        let mut remove_ip_idx: Option<usize> = None;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            for (idx, ip) in
                                app.persisted.settings.excluded_ips.iter().enumerate()
                            {
                                if ip_chip(ui, ip, idx).clicked() {
                                    remove_ip_idx = Some(idx);
                                }
                            }
                        });
                        if let Some(idx) = remove_ip_idx {
                            app.persisted.settings.excluded_ips.remove(idx);
                            split_changed = true;
                        }
                    }
                });

                ui.add_space(14.0);
            });
        });

    if split_changed {
        app.apply_split_tunnel_live();
    }
    if let Some(entry) = launch_app {
        app.launch_app_bypassed(&entry);
    }
}

fn is_valid_ip_or_cidr(raw: &str) -> bool {
    if let Some((ip, prefix)) = raw.split_once('/') {
        if let Ok(p) = prefix.parse::<u8>() {
            if ip.parse::<std::net::Ipv4Addr>().is_ok() {
                return p <= 32;
            }
            if ip.parse::<std::net::Ipv6Addr>().is_ok() {
                return p <= 128;
            }
        }
        false
    } else {
        raw.parse::<std::net::IpAddr>().is_ok()
    }
}

fn render_inline_search(ui: &mut Ui, id_salt: &str, query: &mut String, hint: &str, width: f32) {
    let height = 34.0;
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
    paint_search_icon(
        ui.painter(),
        Pos2::new(rect.left() + 15.0, rect.center().y),
        5.0,
        lerp_color(TEXT_DIM, TEXT_SECONDARY, focus_t),
    );

    let has_text = !query.is_empty();
    let _ = add_centered_singleline(
        ui,
        rect,
        29.0,
        if has_text { 28.0 } else { 10.0 },
        focus_id,
        query,
        hint,
        FontId::new(12.0, FontFamily::Proportional),
        false,
    );

    if has_text {
        let clear_rect = Rect::from_center_size(
            Pos2::new(rect.right() - 15.0, rect.center().y),
            Vec2::new(20.0, 20.0),
        );
        let c_resp = ui.interact(clear_rect, ui.id().with((id_salt, "clr")), Sense::click());
        paint_close_icon(
            ui.painter(),
            clear_rect.center(),
            3.8,
            if c_resp.hovered() {
                TEXT_PRIMARY
            } else {
                TEXT_DIM
            },
        );
        if c_resp.clicked() {
            query.clear();
        }
    }
}

fn render_compact_input(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut String,
    hint: &str,
    width: f32,
) -> bool {
    let height = 32.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let focus_id = ui.id().with(id_salt);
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

    let (_, enter) = add_centered_singleline(
        ui,
        rect,
        9.0,
        9.0,
        focus_id,
        value,
        hint,
        FontId::new(11.5, FontFamily::Proportional),
        false,
    );
    enter
}

fn add_plus_button(ui: &mut Ui, width: f32, label: &str, id_salt: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(ui.id().with((id_salt, "h")), resp.hovered(), 0.12);
        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            lerp_color(BG_CARD_ALT, BG_HOVER, h),
            Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, h)),
            StrokeKind::Inside,
        );
        paint_plus_icon(
            ui.painter(),
            Pos2::new(rect.left() + 13.0, rect.center().y),
            3.6,
            TEXT_PRIMARY,
        );
        ui.painter().text(
            Pos2::new(rect.left() + 22.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::new(11.5, FontFamily::Proportional),
            TEXT_PRIMARY,
        );
    }
    resp.clicked()
}

fn small_pill_btn(
    ui: &mut Ui,
    label: &str,
    accent: Color32,
    id_salt: (&str, usize),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(52.0, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(ui.id().with(id_salt), resp.hovered(), 0.12);
        ui.painter().rect(
            rect,
            CornerRadius::same(6),
            lerp_color(BG_CARD_ALT, with_alpha(accent, 42), h),
            Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, accent, h)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(10.5, FontFamily::Proportional),
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, h),
        );
    }
    resp
}

fn remove_x_button(ui: &mut Ui, id_salt: (&str, usize)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(ui.id().with(id_salt), resp.hovered(), 0.12);
        if h > 0.01 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(6),
                with_alpha(ACCENT_UNSECURED, (h * 44.0) as u8),
            );
        }
        paint_close_icon(
            ui.painter(),
            rect.center(),
            3.8,
            lerp_color(TEXT_DIM, ACCENT_UNSECURED, h),
        );
    }
    resp
}

fn ip_chip(ui: &mut Ui, ip: &str, idx: usize) -> egui::Response {
    let font = FontId::monospace(10.5);
    let galley = ui
        .painter()
        .layout_no_wrap(ip.to_string(), font.clone(), TEXT_PRIMARY);
    let w = galley.size().x + 28.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let h = ui
            .ctx()
            .animate_bool_with_time(ui.id().with(("ipchip", idx)), resp.hovered(), 0.12);
        ui.painter().rect(
            rect,
            CornerRadius::same(6),
            lerp_color(BG_CARD_ALT, Color32::from_rgb(54, 24, 28), h),
            Stroke::new(
                1.0_f32,
                lerp_color(BORDER_SUBTLE, ACCENT_UNSECURED.linear_multiply(0.6), h),
            ),
            StrokeKind::Inside,
        );
        ui.painter().text(
            Pos2::new(rect.left() + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            ip,
            font,
            TEXT_PRIMARY,
        );
        paint_close_icon(
            ui.painter(),
            Pos2::new(rect.right() - 10.0, rect.center().y),
            3.3,
            lerp_color(TEXT_DIM, ACCENT_UNSECURED, h),
        );
    }
    resp.on_hover_text("Click to remove")
}
