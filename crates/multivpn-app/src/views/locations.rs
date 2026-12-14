use crate::app::{MultiVpnApp, Screen};
use crate::theme::{
    self, add_centered_singleline, back_button, lerp_color, paint_chevron, paint_close_icon,
    paint_provider_badge_at, paint_refresh_icon, paint_search_icon, paint_star_icon,
    primary_action_button, truncate_with_ellipsis, BG_CARD, BG_CARD_ALT, BG_HOVER, BG_INPUT,
    BORDER_STRONG, BORDER_SUBTLE, MULLVAD_FG, PIA_FG, TEXT_DIM, TEXT_PRIMARY, TEXT_SECONDARY,
};
use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use multivpn_core::{Provider, ProviderFilter, Relay, ServerCatalog};

pub fn render_locations(app: &mut MultiVpnApp, ui: &mut Ui) {
    let mut clicked_relay: Option<Relay> = None;
    let mut toggle_fav_id: Option<String> = None;

    let avail_w = ui.available_width();
    let content_w = (avail_w - 28.0).clamp(260.0, 560.0);
    let side_pad = ((avail_w - content_w) * 0.5).max(14.0);

    let mv_logged_in = app.persisted.is_logged_in(Provider::Mullvad);
    let pia_logged_in = app.persisted.is_logged_in(Provider::Pia);
    let effective_filter = app.effective_provider_filter();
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

            // Sub-header row: [ <- Back ]  Select location   [ Refresh ]
            ui.horizontal(|ui| {
                if back_button(ui).clicked() {
                    app.navigate(Screen::Dashboard);
                }

                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Select location")
                        .size(15.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (r_rect, r_resp) =
                        ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click());
                    if ui.is_rect_visible(r_rect) {
                        let hover_t = ui.ctx().animate_bool_with_time(
                            r_resp.id.with("h"),
                            r_resp.hovered(),
                            0.14,
                        );
                        let bg = lerp_color(BG_CARD_ALT, BG_HOVER, hover_t);
                        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);
                        ui.painter().rect(
                            r_rect,
                            CornerRadius::same(7),
                            bg,
                            Stroke::new(1.0_f32, border),
                            StrokeKind::Inside,
                        );
                        let angle = if app.relays_loading {
                            (ui.input(|i| i.time) * 5.5) as f32
                        } else {
                            hover_t * 0.5
                        };
                        paint_refresh_icon(
                            ui.painter(),
                            r_rect.center(),
                            6.2,
                            angle,
                            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
                        );
                    }
                    if r_resp
                        .on_hover_text("Refresh server lists")
                        .clicked()
                        && !app.relays_loading
                    {
                        app.refresh_relays();
                    }
                });
            });

            ui.add_space(10.0);

            if !mv_logged_in && !pia_logged_in {
                ui.add_space(64.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new("No accounts signed in")
                            .size(16.0)
                            .strong()
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(
                            "Sign in to Mullvad, PIA, or both to browse and connect to servers.",
                        )
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                    );
                    ui.add_space(18.0);
                    ui.allocate_ui(Vec2::new(200.0, 44.0), |ui| {
                        if primary_action_button(
                            ui,
                            "Manage Accounts",
                            accent,
                            Color32::from_rgb(8, 14, 10),
                            true,
                        )
                        .clicked()
                        {
                            app.navigate(Screen::Accounts);
                        }
                    });
                });
                return;
            }

            // Vertically centered Search Input
            render_search_bar(ui, &mut app.search_query, content_w);

            // Reset user's search-collapse overrides ONLY when the search query actually changes
            if app.search_query != app.last_search_query {
                app.search_collapsed_countries.clear();
                app.search_collapsed_cities.clear();
                app.last_search_query = app.search_query.clone();
            }

            ui.add_space(8.0);

            if mv_logged_in && pia_logged_in {
                render_animated_provider_tabs(
                    ui,
                    &mut app.provider_filter,
                    app.catalog.total_count(),
                    app.catalog.mullvad_count,
                    app.catalog.pia_count,
                    content_w,
                );
                ui.add_space(8.0);
            } else {
                let (prov, count) = if mv_logged_in {
                    (Provider::Mullvad, app.catalog.mullvad_count)
                } else {
                    (Provider::Pia, app.catalog.pia_count)
                };
                let (p_fg, p_bg) = theme::provider_colors(prov);
                let (pill_rect, _) =
                    ui.allocate_exact_size(Vec2::new(content_w, 26.0), Sense::hover());
                if ui.is_rect_visible(pill_rect) {
                    ui.painter().rect(
                        pill_rect,
                        CornerRadius::same(7),
                        BG_CARD,
                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                        StrokeKind::Inside,
                    );
                    let badge = Rect::from_center_size(
                        Pos2::new(pill_rect.left() + 24.0, pill_rect.center().y),
                        Vec2::new(if prov == Provider::Mullvad { 28.0 } else { 32.0 }, 17.0),
                    );
                    paint_provider_badge_at(ui.painter(), badge, prov, p_fg, p_bg);
                    ui.painter().text(
                        Pos2::new(badge.right() + 8.0, pill_rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("{} · {} servers", prov.full_name(), count),
                        FontId::new(11.0, FontFamily::Proportional),
                        TEXT_SECONDARY,
                    );
                }
                ui.add_space(8.0);
            }

            let searching = !app.search_query.trim().is_empty();
            let groups = app.catalog.grouped_allowed(
                effective_filter,
                &app.search_query,
                mv_logged_in,
                pia_logged_in,
            );
            let active_id = app.active_or_selected_relay_id();

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let list_w = (ui.available_width() - 8.0).max(200.0);
                    ui.set_width(list_w);
                    ui.spacing_mut().item_spacing.y = 5.0;

                    if !searching && !app.persisted.favorites.is_empty() {
                        let fav_relays: Vec<Relay> = app
                            .persisted
                            .favorites
                            .iter()
                            .filter_map(|id| app.catalog.find_by_id(id).cloned())
                            .filter(|r| {
                                app.persisted.is_logged_in(r.provider)
                                    && effective_filter.matches(r.provider)
                            })
                            .collect();

                        if !fav_relays.is_empty() {
                            ui.label(
                                egui::RichText::new("FAVORITES")
                                    .size(10.0)
                                    .strong()
                                    .color(TEXT_DIM),
                            );
                            for relay in &fav_relays {
                                let is_sel = active_id.as_deref() == Some(relay.id.as_str());
                                let (clicked, fav_clicked) =
                                    relay_row(ui, relay, list_w, 0.0, true, is_sel, true, accent);
                                if clicked {
                                    clicked_relay = Some(relay.clone());
                                }
                                if fav_clicked {
                                    toggle_fav_id = Some(relay.id.clone());
                                }
                            }
                            ui.add_space(6.0);
                        }
                    }

                    if groups.is_empty() {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(if app.relays_loading {
                                    "Fetching servers..."
                                } else {
                                    "No matching servers"
                                })
                                .size(13.0)
                                .color(TEXT_SECONDARY),
                            );
                        });
                        return;
                    }

                    ui.label(
                        egui::RichText::new("ALL LOCATIONS")
                            .size(10.0)
                            .strong()
                            .color(TEXT_DIM),
                    );

                    for country in &groups {
                        // When searching: auto-expanded by default, AND freely collapsible by user!
                        let c_expanded = if searching {
                            !app.search_collapsed_countries.contains(&country.country_code)
                        } else {
                            app.expanded_countries.contains(&country.country_code)
                        };

                        let (row_clicked, expand_clicked) = country_row(
                            ui,
                            list_w,
                            &country.country_code,
                            &country.country_name,
                            country.has_mullvad,
                            country.has_pia,
                            country.total_relays,
                            c_expanded,
                        );

                        if expand_clicked {
                            if searching {
                                if app.search_collapsed_countries.contains(&country.country_code) {
                                    app.search_collapsed_countries.remove(&country.country_code);
                                } else {
                                    app.search_collapsed_countries
                                        .insert(country.country_code.clone());
                                }
                            } else if app.expanded_countries.contains(&country.country_code) {
                                app.expanded_countries.remove(&country.country_code);
                            } else {
                                app.expanded_countries.insert(country.country_code.clone());
                            }
                        } else if row_clicked {
                            let all_in_country: Vec<Relay> = country
                                .cities
                                .iter()
                                .flat_map(|c| c.relays.iter().cloned())
                                .collect();
                            if let Some(pick) = ServerCatalog::pick_relay(
                                &all_in_country,
                                mv_logged_in,
                                pia_logged_in,
                            ) {
                                clicked_relay = Some(pick);
                            }
                        }

                        if c_expanded {
                            for city in &country.cities {
                                let city_key = format!("{}:{}", country.country_code, city.city);
                                let city_expanded = if searching {
                                    !app.search_collapsed_cities.contains(&city_key)
                                } else {
                                    app.expanded_cities.contains(&city_key)
                                };

                                if city.relays.len() == 1 {
                                    let relay = &city.relays[0];
                                    let is_sel = active_id.as_deref() == Some(relay.id.as_str());
                                    let is_fav = app.persisted.is_favorite(&relay.id);
                                    let (clicked, fav_clicked) = relay_row(
                                        ui, relay, list_w, 12.0, is_fav, is_sel, false, accent,
                                    );
                                    if clicked {
                                        clicked_relay = Some(relay.clone());
                                    }
                                    if fav_clicked {
                                        toggle_fav_id = Some(relay.id.clone());
                                    }
                                } else {
                                    let (city_clicked, city_exp_clicked) = city_row(
                                        ui,
                                        list_w,
                                        &city_key,
                                        &city.city,
                                        city.has_mullvad,
                                        city.has_pia,
                                        city.relays.len(),
                                        city_expanded,
                                    );
                                    if city_exp_clicked {
                                        if searching {
                                            if app.search_collapsed_cities.contains(&city_key) {
                                                app.search_collapsed_cities.remove(&city_key);
                                            } else {
                                                app.search_collapsed_cities.insert(city_key);
                                            }
                                        } else if app.expanded_cities.contains(&city_key) {
                                            app.expanded_cities.remove(&city_key);
                                        } else {
                                            app.expanded_cities.insert(city_key);
                                        }
                                    } else if city_clicked {
                                        if let Some(pick) = ServerCatalog::pick_relay(
                                            &city.relays,
                                            mv_logged_in,
                                            pia_logged_in,
                                        ) {
                                            clicked_relay = Some(pick);
                                        }
                                    }

                                    if city_expanded {
                                        for relay in &city.relays {
                                            let is_sel =
                                                active_id.as_deref() == Some(relay.id.as_str());
                                            let is_fav = app.persisted.is_favorite(&relay.id);
                                            let (clicked, fav_clicked) = relay_row(
                                                ui, relay, list_w, 22.0, is_fav, is_sel, false,
                                                accent,
                                            );
                                            if clicked {
                                                clicked_relay = Some(relay.clone());
                                            }
                                            if fav_clicked {
                                                toggle_fav_id = Some(relay.id.clone());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    ui.add_space(12.0);
                });
        });

    if let Some(fav_id) = toggle_fav_id {
        app.persisted.toggle_favorite(&fav_id);
        app.save_state();
    }

    if let Some(relay) = clicked_relay {
        app.select_and_maybe_connect(relay);
    }
}

/// Strictly width-constrained, EXACT vertically centered search bar with vector icons.
fn render_search_bar(ui: &mut Ui, query: &mut String, width: f32) {
    let height = 36.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());

    let has_text = !query.is_empty();
    let icon_center = Pos2::new(rect.left() + 17.0, rect.center().y);
    let clear_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 16.0, rect.center().y),
        Vec2::new(22.0, 22.0),
    );

    let focus_id = ui.id().with("location_search_input");
    let focused = ui.memory(|m| m.has_focus(focus_id));
    let focus_t = ui
        .ctx()
        .animate_bool_with_time(focus_id.with("anim"), focused, 0.14);

    ui.painter().rect(
        rect,
        CornerRadius::same(9),
        BG_INPUT,
        Stroke::new(1.0_f32, lerp_color(BORDER_SUBTLE, BORDER_STRONG, focus_t)),
        StrokeKind::Inside,
    );
    paint_search_icon(
        ui.painter(),
        icon_center,
        5.5,
        lerp_color(TEXT_DIM, TEXT_SECONDARY, focus_t),
    );

    let right_pad = if has_text { 32.0 } else { 10.0 };
    let _ = add_centered_singleline(
        ui,
        rect,
        31.0,
        right_pad,
        focus_id,
        query,
        "Search country, city, server, or 'pf'...",
        FontId::new(12.5, FontFamily::Proportional),
        false,
    );

    if has_text {
        let c_resp = ui.interact(clear_rect, ui.id().with("search_clear"), Sense::click());
        let h = ui
            .ctx()
            .animate_bool_with_time(c_resp.id.with("h"), c_resp.hovered(), 0.12);
        if h > 0.01 {
            ui.painter().rect_filled(
                clear_rect,
                CornerRadius::same(6),
                theme::with_alpha(TEXT_SECONDARY, (h * 34.0) as u8),
            );
        }
        paint_close_icon(
            ui.painter(),
            clear_rect.center(),
            4.2,
            lerp_color(TEXT_DIM, TEXT_PRIMARY, h),
        );
        if c_resp.clicked() {
            query.clear();
        }
    }
}

/// Animated 3-way segmented filter bar with smooth sliding active indicator pill.
fn render_animated_provider_tabs(
    ui: &mut Ui,
    current: &mut ProviderFilter,
    all_count: usize,
    mv_count: usize,
    pia_count: usize,
    width: f32,
) {
    let height = 32.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());

    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        BG_CARD,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let inner = rect.shrink(3.0);
    let seg_w = inner.width() / 3.0;
    let target_idx = match *current {
        ProviderFilter::All => 0.0_f32,
        ProviderFilter::Mullvad => 1.0_f32,
        ProviderFilter::Pia => 2.0_f32,
    };
    let anim_idx = ui
        .ctx()
        .animate_value_with_time(ui.id().with("prov_tab_slide"), target_idx, 0.16);

    let active_rect = Rect::from_min_size(
        Pos2::new(inner.left() + anim_idx * seg_w, inner.top()),
        Vec2::new(seg_w, inner.height()),
    );
    ui.painter().rect(
        active_rect,
        CornerRadius::same(6),
        Color32::from_rgb(30, 35, 49),
        Stroke::new(1.0_f32, BORDER_STRONG),
        StrokeKind::Inside,
    );

    let tabs = [
        (ProviderFilter::All, format!("All ({all_count})")),
        (ProviderFilter::Mullvad, format!("Mullvad ({mv_count})")),
        (ProviderFilter::Pia, format!("PIA ({pia_count})")),
    ];

    for (idx, (filter, label)) in tabs.into_iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(inner.left() + idx as f32 * seg_w, inner.top()),
            Vec2::new(seg_w, inner.height()),
        );
        let resp = ui.interact(seg_rect, ui.id().with(("ptab", idx)), Sense::click());
        let active = *current == filter;
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered() && !active, 0.12);
        let fg = if active {
            TEXT_PRIMARY
        } else {
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t * 0.6)
        };
        ui.painter().text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            &label,
            FontId::new(11.0, FontFamily::Proportional),
            fg,
        );
        if resp.clicked() {
            *current = filter;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn country_row(
    ui: &mut Ui,
    width: f32,
    code: &str,
    name: &str,
    has_mv: bool,
    has_pia: bool,
    count: usize,
    expanded: bool,
) -> (bool, bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::hover());

    let exp_w = 34.0;
    let main_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right() - exp_w, rect.bottom()));
    let exp_rect = Rect::from_min_max(Pos2::new(rect.right() - exp_w, rect.top()), rect.max);

    let main_resp = ui.interact(main_rect, ui.id().with(("country_m", code)), Sense::click());
    let exp_resp = ui.interact(exp_rect, ui.id().with(("country_e", code)), Sense::click());

    if ui.is_rect_visible(rect) {
        let hovered = main_resp.hovered() || exp_resp.hovered();
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(main_resp.id.with("h"), hovered, 0.12);
        let open_t = ui
            .ctx()
            .animate_bool_with_time(exp_resp.id.with("open"), expanded, 0.16);

        let bg = lerp_color(BG_CARD, BG_HOVER, hover_t);
        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t * 0.7);
        ui.painter().rect(
            rect,
            CornerRadius::same(8),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let count_str = count.to_string();
        let count_galley = ui.painter().layout_no_wrap(
            count_str,
            FontId::new(10.5, FontFamily::Proportional),
            TEXT_DIM,
        );
        let count_right = exp_rect.left() - 6.0;
        ui.painter().galley(
            Pos2::new(
                count_right - count_galley.size().x,
                rect.center().y - count_galley.size().y * 0.5,
            ),
            count_galley.clone(),
            TEXT_DIM,
        );

        let mut dot_x = count_right - count_galley.size().x - 10.0;
        if has_pia {
            ui.painter()
                .circle_filled(Pos2::new(dot_x, rect.center().y), 3.2, PIA_FG);
            dot_x -= 10.0;
        }
        if has_mv {
            ui.painter()
                .circle_filled(Pos2::new(dot_x, rect.center().y), 3.2, MULLVAD_FG);
            dot_x -= 10.0;
        }

        let name_font = FontId::new(13.0, FontFamily::Proportional);
        let max_name_w = (dot_x - (rect.left() + 12.0) - 6.0).max(40.0);
        let display_name = truncate_with_ellipsis(ui.painter(), name, &name_font, max_name_w);
        ui.painter().text(
            Pos2::new(rect.left() + 12.0, rect.center().y),
            Align2::LEFT_CENTER,
            display_name,
            name_font,
            TEXT_PRIMARY,
        );

        paint_chevron(
            ui.painter(),
            exp_rect.center(),
            4.5,
            open_t,
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
        );
    }

    (main_resp.clicked(), exp_resp.clicked())
}

#[allow(clippy::too_many_arguments)]
fn city_row(
    ui: &mut Ui,
    full_width: f32,
    city_key: &str,
    city: &str,
    has_mv: bool,
    has_pia: bool,
    count: usize,
    expanded: bool,
) -> (bool, bool) {
    let indent = 12.0;
    let (outer, _) = ui.allocate_exact_size(Vec2::new(full_width, 32.0), Sense::hover());
    let rect = Rect::from_min_max(Pos2::new(outer.left() + indent, outer.top()), outer.max);

    let exp_w = 32.0;
    let main_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right() - exp_w, rect.bottom()));
    let exp_rect = Rect::from_min_max(Pos2::new(rect.right() - exp_w, rect.top()), rect.max);

    let main_resp = ui.interact(main_rect, ui.id().with(("city_m", city_key)), Sense::click());
    let exp_resp = ui.interact(exp_rect, ui.id().with(("city_e", city_key)), Sense::click());

    if ui.is_rect_visible(rect) {
        let hovered = main_resp.hovered() || exp_resp.hovered();
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(main_resp.id.with("h"), hovered, 0.12);
        let open_t = ui
            .ctx()
            .animate_bool_with_time(exp_resp.id.with("open"), expanded, 0.16);

        let bg = lerp_color(Color32::from_rgb(14, 16, 22), BG_HOVER, hover_t);
        ui.painter().rect_filled(rect, CornerRadius::same(7), bg);

        let count_str = count.to_string();
        let count_galley = ui.painter().layout_no_wrap(
            count_str,
            FontId::new(10.0, FontFamily::Proportional),
            TEXT_DIM,
        );
        let count_right = exp_rect.left() - 6.0;
        ui.painter().galley(
            Pos2::new(
                count_right - count_galley.size().x,
                rect.center().y - count_galley.size().y * 0.5,
            ),
            count_galley.clone(),
            TEXT_DIM,
        );

        let mut dot_x = count_right - count_galley.size().x - 9.0;
        if has_pia {
            ui.painter()
                .circle_filled(Pos2::new(dot_x, rect.center().y), 2.8, PIA_FG);
            dot_x -= 9.0;
        }
        if has_mv {
            ui.painter()
                .circle_filled(Pos2::new(dot_x, rect.center().y), 2.8, MULLVAD_FG);
            dot_x -= 9.0;
        }

        let city_font = FontId::new(12.2, FontFamily::Proportional);
        let max_city_w = (dot_x - (rect.left() + 10.0) - 6.0).max(40.0);
        let display_city = truncate_with_ellipsis(ui.painter(), city, &city_font, max_city_w);
        ui.painter().text(
            Pos2::new(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            display_city,
            city_font,
            TEXT_PRIMARY,
        );

        paint_chevron(
            ui.painter(),
            exp_rect.center(),
            4.2,
            open_t,
            lerp_color(TEXT_DIM, TEXT_PRIMARY, hover_t),
        );
    }

    (main_resp.clicked(), exp_resp.clicked())
}

#[allow(clippy::too_many_arguments)]
fn relay_row(
    ui: &mut Ui,
    relay: &Relay,
    full_width: f32,
    indent: f32,
    is_fav: bool,
    is_selected: bool,
    show_location: bool,
    accent: Color32,
) -> (bool, bool) {
    let (outer, _) = ui.allocate_exact_size(Vec2::new(full_width, 32.0), Sense::hover());
    let rect = Rect::from_min_max(Pos2::new(outer.left() + indent, outer.top()), outer.max);

    let star_w = 28.0;
    let star_rect = Rect::from_min_max(Pos2::new(rect.right() - star_w, rect.top()), rect.max);
    let main_rect = Rect::from_min_max(rect.min, Pos2::new(star_rect.left(), rect.bottom()));

    let main_resp = ui.interact(main_rect, ui.id().with(("relay_m", &relay.id)), Sense::click());
    let star_resp = ui.interact(star_rect, ui.id().with(("relay_s", &relay.id)), Sense::click());

    if ui.is_rect_visible(rect) {
        let hover_t = ui.ctx().animate_bool_with_time(
            main_resp.id.with("h"),
            main_resp.hovered() || star_resp.hovered(),
            0.12,
        );

        let base_bg = if is_selected {
            theme::with_alpha(accent, 28)
        } else {
            Color32::from_rgb(13, 15, 21)
        };
        let bg = lerp_color(base_bg, BG_HOVER, hover_t * 0.75);
        let border = if is_selected {
            accent.linear_multiply(0.55)
        } else {
            lerp_color(Color32::TRANSPARENT, BORDER_SUBTLE, hover_t)
        };

        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let (p_fg, p_bg) = theme::provider_colors(relay.provider);
        let badge_w = if relay.provider == Provider::Mullvad {
            28.0
        } else {
            32.0
        };
        let badge_rect = Rect::from_center_size(
            Pos2::new(rect.left() + 8.0 + badge_w * 0.5, rect.center().y),
            Vec2::new(badge_w, 18.0),
        );
        paint_provider_badge_at(ui.painter(), badge_rect, relay.provider, p_fg, p_bg);

        let mut right_cursor = star_rect.left() - 4.0;
        let paint_tag = |right_x: &mut f32, tag: &str, color: Color32| {
            let tw = (tag.len() as f32 * 6.0 + 10.0).max(24.0);
            let tr = Rect::from_center_size(
                Pos2::new(*right_x - tw * 0.5, rect.center().y),
                Vec2::new(tw, 17.0),
            );
            ui.painter().rect(
                tr,
                CornerRadius::same(4),
                BG_CARD_ALT,
                Stroke::new(1.0_f32, BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            ui.painter().text(
                tr.center(),
                Align2::CENTER_CENTER,
                tag,
                FontId::new(9.5, FontFamily::Proportional),
                color,
            );
            *right_x = tr.left() - 5.0;
        };

        if relay.port_forward {
            paint_tag(&mut right_cursor, "PF", PIA_FG);
        }
        if relay.owned {
            paint_tag(&mut right_cursor, "OWN", MULLVAD_FG);
        }

        // Cleanly ellipsis-truncated label so it NEVER cuts mid-letter!
        let label_left = badge_rect.right() + 8.0;
        let max_label_w = (right_cursor - label_left - 4.0).max(24.0);
        let raw_text = if show_location {
            format!("{} · {}", relay.location_title(), relay.display_label)
        } else if relay.city.eq_ignore_ascii_case(&relay.country_name) {
            relay.display_label.clone()
        } else {
            format!("{} ({})", relay.display_label, relay.city)
        };
        let label_font = FontId::new(11.5, FontFamily::Proportional);
        let display_text = truncate_with_ellipsis(ui.painter(), &raw_text, &label_font, max_label_w);
        ui.painter().text(
            Pos2::new(label_left, rect.center().y),
            Align2::LEFT_CENTER,
            display_text,
            label_font,
            TEXT_PRIMARY,
        );

        let star_hover = ui
            .ctx()
            .animate_bool_with_time(star_resp.id.with("h"), star_resp.hovered(), 0.12);
        let star_color = if is_fav {
            MULLVAD_FG
        } else {
            lerp_color(TEXT_DIM, MULLVAD_FG, star_hover)
        };
        paint_star_icon(ui.painter(), star_rect.center(), 5.8, is_fav, star_color);
    }

    (main_resp.clicked(), star_resp.clicked())
}
