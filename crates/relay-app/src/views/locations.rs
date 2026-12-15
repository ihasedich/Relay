use crate::app::{RelayApp, Screen};
use crate::theme::{
    self, add_centered_singleline, centered_column, ease_in_out_cubic, ease_out_quint, lerp_color,
    paint_bolt_icon, paint_chevron, paint_close_icon, paint_ping_badge, paint_provider_badge_at,
    paint_refresh_icon, paint_search_icon, paint_star_icon, primary_action_button, section_heading,
    truncate_with_ellipsis, with_alpha, ACCENT_CONNECTING, BG_CARD, BG_CARD_ALT, BG_HOVER,
    BG_INPUT, BORDER_STRONG, BORDER_SUBTLE, MULLVAD_FG, PIA_FG, PROTON_FG, TEXT_DIM, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};
use relay_core::{Provider, ProviderFilter, Relay, ServerCatalog};

pub fn render_locations(app: &mut RelayApp, ui: &mut Ui) {
    let mut clicked_relay: Option<Relay> = None;
    let mut toggle_fav_id: Option<String> = None;
    let mut connect_fastest_clicked = false;
    let mut city_to_ping: Option<(String, Vec<Relay>)> = None;

    let avail_w = ui.available_width();
    let content_w = (avail_w - 28.0).clamp(260.0, 560.0);

    let allow_mv = app.persisted.is_logged_in(Provider::Mullvad);
    let allow_pia = app.persisted.is_logged_in(Provider::Pia);
    let allow_proton = app.persisted.is_logged_in(Provider::Proton);
    let logged_in_count =
        usize::from(allow_mv) + usize::from(allow_pia) + usize::from(allow_proton);
    let accent = app.accent();

    centered_column(ui, content_w, 10.0, 6.0, |ui| {
        if logged_in_count == 0 {
            ui.add_space(64.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("No accounts signed in")
                        .size(15.0)
                        .strong()
                        .color(TEXT_PRIMARY),
                );
                ui.add_space(16.0);
                ui.allocate_ui(Vec2::new(180.0, 44.0), |ui| {
                    if primary_action_button(
                        ui,
                        "Add account",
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

        // Compact search bar + Sort (Ping / A-Z) pill + inline refresh button
        theme::aligned_row(ui, content_w, 34.0, |ui| {
            let gap = 8.0;
            ui.spacing_mut().item_spacing.x = gap;
            let sort_w = 58.0;
            let refresh_w = 34.0;
            let search_w = (content_w - sort_w - refresh_w - gap * 2.0).max(120.0);
            render_search_bar(ui, &mut app.search_query, search_w);

            if sort_ping_button(ui, sort_w, app.sort_by_ping, accent).clicked() {
                app.sort_by_ping = !app.sort_by_ping;
            }

            let busy = app.relays_loading || app.pings_loading;
            let (r_rect, r_resp) =
                ui.allocate_exact_size(Vec2::new(refresh_w, 34.0), Sense::click());
            let r_resp = r_resp.on_hover_cursor(CursorIcon::PointingHand);
            if ui.is_rect_visible(r_rect) {
                let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                    r_resp.id.with("h"),
                    r_resp.hovered(),
                    0.14,
                ));
                let down = r_resp.is_pointer_button_down_on() && !busy;
                let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
                    r_resp.id.with("p"),
                    down,
                    if down { 0.06 } else { 0.14 },
                ));
                let draw_rect = Rect::from_center_size(
                    r_rect.center(),
                    r_rect.size() * (1.0 - 0.04 * press_t),
                );
                let bg = lerp_color(
                    lerp_color(BG_CARD_ALT, BG_HOVER, hover_t),
                    Color32::from_rgb(36, 41, 56),
                    press_t,
                );
                let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);
                ui.painter().rect(
                    draw_rect,
                    CornerRadius::same(9),
                    bg,
                    Stroke::new(1.0_f32, border),
                    StrokeKind::Inside,
                );
                let angle = if busy {
                    ui.ctx().request_repaint();
                    (ui.input(|i| i.time) * 5.5) as f32
                } else {
                    hover_t * 0.5
                };
                paint_refresh_icon(
                    ui.painter(),
                    draw_rect.center(),
                    6.2,
                    angle,
                    lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
                );
            }
            if r_resp
                .on_hover_text("Refresh servers & re-ping")
                .clicked()
                && !app.relays_loading
            {
                app.refresh_relays();
            }
        });

        // Reset user's search-collapse overrides ONLY when the search query actually changes
        if app.search_query != app.last_search_query {
            app.search_collapsed_countries.clear();
            app.search_collapsed_cities.clear();
            app.last_search_query = app.search_query.clone();
        }

        ui.add_space(7.0);

        let total_visible = app.catalog.visible_count(allow_mv, allow_pia, allow_proton);

        if logged_in_count >= 2 {
            let show_counts = (logged_in_count == 2 && content_w >= 320.0) || content_w >= 430.0;
            let mut tabs: Vec<(ProviderFilter, String)> = Vec::with_capacity(4);
            tabs.push((
                ProviderFilter::All,
                if show_counts {
                    format!("All ({total_visible})")
                } else {
                    "All".to_string()
                },
            ));
            if allow_mv {
                tabs.push((
                    ProviderFilter::Mullvad,
                    if show_counts {
                        format!("Mullvad ({})", app.catalog.mullvad_count)
                    } else {
                        "Mullvad".to_string()
                    },
                ));
            }
            if allow_pia {
                tabs.push((
                    ProviderFilter::Pia,
                    if show_counts {
                        format!("PIA ({})", app.catalog.pia_count)
                    } else {
                        "PIA".to_string()
                    },
                ));
            }
            if allow_proton {
                tabs.push((
                    ProviderFilter::Proton,
                    if show_counts {
                        format!("Proton ({})", app.catalog.proton_count)
                    } else {
                        "Proton".to_string()
                    },
                ));
            }

            let active_idx = tabs
                .iter()
                .position(|(f, _)| *f == app.provider_filter)
                .unwrap_or(0);
            let label_refs: Vec<&str> = tabs.iter().map(|(_, s)| s.as_str()).collect();
            if let Some(new_idx) = theme::segmented_tabs(ui, &label_refs, active_idx, accent) {
                if let Some((filter, _)) = tabs.get(new_idx) {
                    app.provider_filter = *filter;
                }
            }
        } else {
            let prov = if allow_mv {
                Provider::Mullvad
            } else if allow_pia {
                Provider::Pia
            } else {
                Provider::Proton
            };
            let (p_fg, p_bg) = theme::provider_colors(prov);
            let badge_w = if prov.short_tag().len() <= 2 {
                28.0
            } else {
                32.0
            };
            let (pill_rect, _) =
                ui.allocate_exact_size(Vec2::new(content_w, 28.0), Sense::hover());
            if ui.is_rect_visible(pill_rect) {
                ui.painter().rect(
                    pill_rect,
                    CornerRadius::same(8),
                    BG_CARD,
                    Stroke::new(1.0_f32, BORDER_SUBTLE),
                    StrokeKind::Inside,
                );
                let badge = Rect::from_center_size(
                    Pos2::new(pill_rect.left() + 8.0 + badge_w * 0.5, pill_rect.center().y),
                    Vec2::new(badge_w, 17.0),
                );
                paint_provider_badge_at(ui.painter(), badge, prov, p_fg, p_bg);
                ui.painter().text(
                    Pos2::new(badge.right() + 8.0, pill_rect.center().y),
                    Align2::LEFT_CENTER,
                    format!("{} · {} servers", prov.display_name(), total_visible),
                    FontId::new(11.5, FontFamily::Proportional),
                    TEXT_SECONDARY,
                );
            }
        }
    });

    if logged_in_count == 0 {
        return;
    }

    let _ = app.effective_provider_filter();
    let eff_filter = match (allow_mv, allow_pia, allow_proton) {
        (true, false, false) => ProviderFilter::Mullvad,
        (false, true, false) => ProviderFilter::Pia,
        (false, false, true) => ProviderFilter::Proton,
        _ => match app.provider_filter {
            ProviderFilter::Mullvad if !allow_mv => ProviderFilter::All,
            ProviderFilter::Pia if !allow_pia => ProviderFilter::All,
            ProviderFilter::Proton if !allow_proton => ProviderFilter::All,
            other => other,
        },
    };

    let searching = !app.search_query.trim().is_empty();
    let mut groups = app.catalog.grouped_allowed(
        eff_filter,
        &app.search_query,
        allow_mv,
        allow_pia,
        allow_proton,
    );
    if app.sort_by_ping {
        for country in &mut groups {
            for city in &mut country.cities {
                city.relays.sort_by(|a, b| {
                    let pa = app.relay_ping_ms(a).unwrap_or(u32::MAX);
                    let pb = app.relay_ping_ms(b).unwrap_or(u32::MAX);
                    pa.cmp(&pb).then_with(|| a.display_label.cmp(&b.display_label))
                });
            }
            country.cities.sort_by(|a, b| {
                let pa = app.city_best_ping_ms(&a.relays).unwrap_or(u32::MAX);
                let pb = app.city_best_ping_ms(&b.relays).unwrap_or(u32::MAX);
                pa.cmp(&pb).then_with(|| a.city.cmp(&b.city))
            });
        }
        groups.sort_by(|a, b| {
            let pa = app.country_best_ping_ms(a).unwrap_or(u32::MAX);
            let pb = app.country_best_ping_ms(b).unwrap_or(u32::MAX);
            pa.cmp(&pb).then_with(|| a.country_name.cmp(&b.country_name))
        });
    }
    let active_id = app.active_or_selected_relay_id();
    let fastest_preview: Option<(String, u32)> = app
        .current_fastest_relay(eff_filter)
        .map(|(r, ms)| (r.location_title(), ms));

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            centered_column(ui, content_w, 2.0, 14.0, |ui| {
                let list_w = content_w;
                ui.spacing_mut().item_spacing.y = 5.0;

                // Quick-connect Fastest server card (respects active provider filter)
                if !searching && !groups.is_empty() {
                    if fastest_server_card(
                        ui,
                        list_w,
                        fastest_preview.as_ref().map(|(loc, ms)| (loc.as_str(), *ms)),
                        app.finding_fastest,
                        app.pings_loading,
                        accent,
                    )
                    .clicked()
                    {
                        connect_fastest_clicked = true;
                    }
                    ui.add_space(4.0);
                }

                let mut shown_fav_ids: Vec<String> = Vec::new();
                if !searching && !app.persisted.favorites.is_empty() {
                    let fav_relays: Vec<Relay> = app
                        .persisted
                        .favorites
                        .iter()
                        .filter_map(|id| app.catalog.find_by_id(id).cloned())
                        .filter(|r| {
                            app.persisted.is_logged_in(r.provider) && eff_filter.matches(r.provider)
                        })
                        .collect();

                    if !fav_relays.is_empty() {
                        section_heading(ui, "Favorites");
                        ui.push_id("favorites_section", |ui| {
                            for relay in &fav_relays {
                                shown_fav_ids.push(relay.id.clone());
                                let is_sel = active_id.as_deref() == Some(relay.id.as_str());
                                let ping_ms = app.relay_ping_ms(relay);
                                let (clicked, fav_clicked) = relay_row(
                                    ui, relay, list_w, 0.0, true, is_sel, true, ping_ms, accent,
                                );
                                if clicked {
                                    clicked_relay = Some(relay.clone());
                                }
                                if fav_clicked {
                                    toggle_fav_id = Some(relay.id.clone());
                                }
                            }
                        });
                        ui.add_space(6.0);
                    }
                }

                if !searching && !app.persisted.recent_relays.is_empty() {
                    let recent_relays: Vec<Relay> = app
                        .persisted
                        .recent_relays
                        .iter()
                        .filter(|id| !shown_fav_ids.iter().any(|f| f == *id))
                        .filter_map(|id| app.catalog.find_by_id(id).cloned())
                        .filter(|r| {
                            app.persisted.is_logged_in(r.provider) && eff_filter.matches(r.provider)
                        })
                        .take(3)
                        .collect();

                    if !recent_relays.is_empty() {
                        section_heading(ui, "Recent");
                        ui.push_id("recents_section", |ui| {
                            for relay in &recent_relays {
                                let is_sel = active_id.as_deref() == Some(relay.id.as_str());
                                let is_fav = app.persisted.is_favorite(&relay.id);
                                let ping_ms = app.relay_ping_ms(relay);
                                let (clicked, fav_clicked) = relay_row(
                                    ui, relay, list_w, 0.0, is_fav, is_sel, true, ping_ms, accent,
                                );
                                if clicked {
                                    clicked_relay = Some(relay.clone());
                                }
                                if fav_clicked {
                                    toggle_fav_id = Some(relay.id.clone());
                                }
                            }
                        });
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

                section_heading(ui, "All locations");

                ui.push_id("all_locations_section", |ui| {
                    for country in &groups {
                        let mut country_open = if searching {
                            !app.search_collapsed_countries
                                .contains(&country.country_code)
                        } else {
                            app.expanded_countries.contains(&country.country_code)
                        };

                        let country_ping = app.country_best_ping_ms(country);
                        let (row_clicked, expand_clicked) = country_row(
                            ui,
                            list_w,
                            &country.country_code,
                            &country.country_name,
                            country.has_mullvad,
                            country.has_pia,
                            country.has_proton,
                            country.total_relays,
                            country_ping,
                            country_open,
                        );

                        if expand_clicked {
                            if searching {
                                if app
                                    .search_collapsed_countries
                                    .contains(&country.country_code)
                                {
                                    app.search_collapsed_countries
                                        .remove(&country.country_code);
                                } else {
                                    app.search_collapsed_countries
                                        .insert(country.country_code.clone());
                                }
                            } else if app.expanded_countries.contains(&country.country_code) {
                                app.expanded_countries.remove(&country.country_code);
                            } else {
                                app.expanded_countries.insert(country.country_code.clone());
                            }
                            country_open = !country_open;
                        } else if row_clicked {
                            let all_in_country: Vec<Relay> = country
                                .cities
                                .iter()
                                .flat_map(|c| c.relays.iter().cloned())
                                .collect();
                            if let Some(pick) = ServerCatalog::pick_relay(
                                &all_in_country,
                                allow_mv,
                                allow_pia,
                                allow_proton,
                            ) {
                                clicked_relay = Some(pick);
                            }
                        }

                        theme::animated_reveal(
                            ui,
                            egui::Id::new(("loc_country_body", &country.country_code)),
                            country_open,
                            0.20,
                            |ui| {
                                for city in &country.cities {
                                    let city_key =
                                        format!("{}:{}", country.country_code, city.city);
                                    let mut city_open = if searching {
                                        !app.search_collapsed_cities.contains(&city_key)
                                    } else {
                                        app.expanded_cities.contains(&city_key)
                                    };

                                    if city.relays.len() == 1 {
                                        let relay = &city.relays[0];
                                        let is_sel =
                                            active_id.as_deref() == Some(relay.id.as_str());
                                        let is_fav = app.persisted.is_favorite(&relay.id);
                                        let ping_ms = app.relay_ping_ms(relay);
                                        let (clicked, fav_clicked) = relay_row(
                                            ui, relay, list_w, 12.0, is_fav, is_sel, false,
                                            ping_ms, accent,
                                        );
                                        if clicked {
                                            clicked_relay = Some(relay.clone());
                                        }
                                        if fav_clicked {
                                            toggle_fav_id = Some(relay.id.clone());
                                        }
                                    } else {
                                        let city_ping = app.city_best_ping_ms(&city.relays);
                                        let (city_clicked, city_exp_clicked) = city_row(
                                            ui,
                                            list_w,
                                            &city_key,
                                            &city.city,
                                            city.has_mullvad,
                                            city.has_pia,
                                            city.has_proton,
                                            city.relays.len(),
                                            city_ping,
                                            city_open,
                                        );
                                        if city_exp_clicked {
                                            if searching {
                                                if app.search_collapsed_cities.contains(&city_key) {
                                                    app.search_collapsed_cities.remove(&city_key);
                                                } else {
                                                    app.search_collapsed_cities
                                                        .insert(city_key.clone());
                                                }
                                            } else if app.expanded_cities.contains(&city_key) {
                                                app.expanded_cities.remove(&city_key);
                                            } else {
                                                app.expanded_cities.insert(city_key.clone());
                                            }
                                            city_open = !city_open;
                                            if city_open {
                                                city_to_ping = Some((
                                                    city_key.clone(),
                                                    city.relays.clone(),
                                                ));
                                            }
                                        } else if city_clicked {
                                            if let Some(pick) = ServerCatalog::pick_relay(
                                                &city.relays,
                                                allow_mv,
                                                allow_pia,
                                                allow_proton,
                                            ) {
                                                clicked_relay = Some(pick);
                                            }
                                        }

                                        theme::animated_reveal(
                                            ui,
                                            egui::Id::new(("loc_city_body", &city_key)),
                                            city_open,
                                            0.18,
                                            |ui| {
                                                for relay in &city.relays {
                                                    let is_sel = active_id.as_deref()
                                                        == Some(relay.id.as_str());
                                                    let is_fav =
                                                        app.persisted.is_favorite(&relay.id);
                                                    let ping_ms = app.relay_ping_ms(relay);
                                                    let (clicked, fav_clicked) = relay_row(
                                                        ui, relay, list_w, 22.0, is_fav, is_sel,
                                                        false, ping_ms, accent,
                                                    );
                                                    if clicked {
                                                        clicked_relay = Some(relay.clone());
                                                    }
                                                    if fav_clicked {
                                                        toggle_fav_id = Some(relay.id.clone());
                                                    }
                                                }
                                            },
                                        );
                                    }
                                }
                            },
                        );
                    }
                });

                ui.add_space(12.0);
            });
        });

    if let Some((city_key, relays)) = city_to_ping {
        app.ping_city_relays(&city_key, &relays);
    }

    if let Some(fav_id) = toggle_fav_id {
        app.persisted.toggle_favorite(&fav_id);
        app.save_state();
    }

    if connect_fastest_clicked {
        if app.finding_fastest {
            app.disconnect();
        } else {
            app.connect_fastest(eff_filter);
        }
    } else if let Some(relay) = clicked_relay {
        app.select_and_maybe_connect(relay);
    }
}

fn sort_ping_button(ui: &mut Ui, width: f32, sort_by_ping: bool, accent: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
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
        let active_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("a"),
            sort_by_ping,
            0.16,
        ));
        let draw_rect =
            Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.035 * press_t));
        let bg = lerp_color(
            lerp_color(BG_CARD_ALT, BG_HOVER, hover_t),
            lerp_color(with_alpha(accent, 30), with_alpha(accent, 44), hover_t),
            active_t,
        );
        let border = lerp_color(
            lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t),
            accent.linear_multiply(0.75),
            active_t,
        );
        let fg = lerp_color(
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
            accent,
            active_t,
        );
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(9),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            draw_rect.center(),
            Align2::CENTER_CENTER,
            if sort_by_ping { "Ping" } else { "A–Z" },
            FontId::new(11.5, FontFamily::Proportional),
            fg,
        );
    }
    resp.on_hover_text(if sort_by_ping {
        "Sorted by lowest ping (click for A–Z)"
    } else {
        "Sort servers by lowest ping"
    })
}

fn fastest_server_card(
    ui: &mut Ui,
    width: f32,
    preview: Option<(&str, u32)>,
    finding: bool,
    pings_loading: bool,
    accent: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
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
        let draw_rect = Rect::from_center_size(
            rect.center(),
            Vec2::new(
                rect.width() * (1.0 - 0.008 * press_t),
                rect.height() * (1.0 - 0.03 * press_t),
            ),
        );

        let tone = if finding { ACCENT_CONNECTING } else { accent };
        let bg = lerp_color(
            lerp_color(with_alpha(tone, 18), with_alpha(tone, 34), hover_t),
            with_alpha(tone, 48),
            press_t,
        );
        let border = tone.linear_multiply(if finding { 0.78 } else { 0.45 + 0.30 * hover_t });
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(9),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        // Left lightning badge
        let icon_rect = Rect::from_center_size(
            Pos2::new(draw_rect.left() + 23.0, draw_rect.center().y),
            Vec2::splat(26.0),
        );
        ui.painter().rect(
            icon_rect,
            CornerRadius::same(7),
            with_alpha(tone, 36),
            Stroke::new(1.0_f32, tone.linear_multiply(0.55)),
            StrokeKind::Inside,
        );
        let bolt_col = if finding {
            ui.ctx().request_repaint();
            let pulse = 0.5 + 0.5 * ((ui.input(|i| i.time) * 5.0).sin() as f32 * 0.5 + 0.5);
            with_alpha(ACCENT_CONNECTING, (pulse * 255.0) as u8)
        } else {
            accent
        };
        paint_bolt_icon(ui.painter(), icon_rect.center(), 6.0, bolt_col);

        // Right chevron + live fastest ping
        paint_chevron(
            ui.painter(),
            Pos2::new(draw_rect.right() - 14.0 + hover_t * 1.8, draw_rect.center().y),
            4.5,
            0.0,
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t),
        );
        let mut right_limit = draw_rect.right() - 25.0;
        if let Some((_, ms)) = preview.filter(|_| !finding) {
            right_limit = paint_ping_badge(ui.painter(), right_limit, draw_rect.center().y, ms) - 8.0;
        }

        let text_x = icon_rect.right() + 10.0;
        let max_w = (right_limit - text_x).max(40.0);
        ui.painter().text(
            Pos2::new(text_x, draw_rect.center().y - 6.5),
            Align2::LEFT_CENTER,
            if finding {
                "Finding fastest server..."
            } else {
                "Fastest server"
            },
            FontId::new(12.5, FontFamily::Proportional),
            TEXT_PRIMARY,
        );
        let sub = if finding {
            "Testing lowest-ping relays".to_string()
        } else if let Some((loc, _)) = preview {
            loc.to_string()
        } else if pings_loading {
            "Measuring latency...".to_string()
        } else {
            "Auto-connect to lowest ping".to_string()
        };
        let sub_font = FontId::new(10.5, FontFamily::Proportional);
        let trunc_sub = truncate_with_ellipsis(ui.painter(), &sub, &sub_font, max_w);
        ui.painter().text(
            Pos2::new(text_x, draw_rect.center().y + 7.5),
            Align2::LEFT_CENTER,
            trunc_sub,
            sub_font,
            TEXT_SECONDARY,
        );
    }
    resp
}

/// Strictly width-constrained, EXACT vertically centered search bar with vector icons.
fn render_search_bar(ui: &mut Ui, query: &mut String, width: f32) {
    let height = 34.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());

    let has_text = !query.is_empty();
    let icon_center = Pos2::new(rect.left() + 16.0, rect.center().y);
    let clear_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 16.0, rect.center().y),
        Vec2::new(22.0, 22.0),
    );

    let focus_id = ui.id().with("location_search_input");
    let focused = ui.memory(|m| m.has_focus(focus_id));
    let focus_t = ease_out_quint(
        ui.ctx()
            .animate_bool_with_time(focus_id.with("anim"), focused, 0.14),
    );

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
        30.0,
        right_pad,
        focus_id,
        query,
        "Search servers...",
        FontId::new(12.5, FontFamily::Proportional),
        false,
    );

    if has_text {
        let c_resp = ui
            .interact(clear_rect, ui.id().with("search_clear"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let h = ease_out_quint(ui.ctx().animate_bool_with_time(
            c_resp.id.with("h"),
            c_resp.hovered(),
            0.12,
        ));
        let down = c_resp.is_pointer_button_down_on();
        let p = ease_out_quint(ui.ctx().animate_bool_with_time(
            c_resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.12 },
        ));
        let draw_clear =
            Rect::from_center_size(clear_rect.center(), clear_rect.size() * (1.0 - 0.06 * p));
        if h > 0.01 || p > 0.01 {
            ui.painter().rect_filled(
                draw_clear,
                CornerRadius::same(6),
                with_alpha(TEXT_SECONDARY, ((h * 34.0) + (p * 18.0)) as u8),
            );
        }
        paint_close_icon(
            ui.painter(),
            draw_clear.center(),
            4.2 * (1.0 - 0.06 * p),
            lerp_color(TEXT_DIM, TEXT_PRIMARY, h.max(p)),
        );
        if c_resp.clicked() {
            query.clear();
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
    has_proton: bool,
    count: usize,
    ping_ms: Option<u32>,
    expanded: bool,
) -> (bool, bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::hover());

    let exp_w = 34.0;
    let main_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right() - exp_w, rect.bottom()));
    let exp_rect = Rect::from_min_max(Pos2::new(rect.right() - exp_w, rect.top()), rect.max);

    let main_resp = ui
        .interact(main_rect, ui.id().with(("country_m", code)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let exp_resp = ui
        .interact(exp_rect, ui.id().with(("country_e", code)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hovered = main_resp.hovered() || exp_resp.hovered();
        let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            main_resp.id.with("h"),
            hovered,
            0.14,
        ));
        let exp_hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            exp_resp.id.with("eh"),
            exp_resp.hovered(),
            0.12,
        ));
        let down = main_resp.is_pointer_button_down_on() || exp_resp.is_pointer_button_down_on();
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            main_resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.14 },
        ));
        let open_t = ease_in_out_cubic(ui.ctx().animate_bool_with_time(
            exp_resp.id.with("open"),
            expanded,
            0.18,
        ));

        let draw_rect = Rect::from_center_size(
            rect.center(),
            Vec2::new(
                rect.width() * (1.0 - 0.008 * press_t),
                rect.height() * (1.0 - 0.03 * press_t),
            ),
        );

        let bg = lerp_color(
            lerp_color(BG_CARD, BG_HOVER, hover_t),
            Color32::from_rgb(35, 40, 54),
            press_t,
        );
        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, (hover_t * 0.75).max(press_t));
        ui.painter().rect(
            draw_rect,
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
                draw_rect.center().y - count_galley.size().y * 0.5,
            ),
            count_galley.clone(),
            TEXT_DIM,
        );

        let mut badge_right = count_right - count_galley.size().x - 8.0;
        if let Some(ms) = ping_ms {
            badge_right = paint_ping_badge(ui.painter(), badge_right, draw_rect.center().y, ms) - 8.0;
        }
        let mut paint_mini_badge = |prov: Provider| {
            let tag = prov.short_tag();
            let bw = if tag.len() <= 2 { 22.0 } else { 26.0 };
            let b_rect = Rect::from_center_size(
                Pos2::new(badge_right - bw * 0.5, draw_rect.center().y),
                Vec2::new(bw, 16.0),
            );
            let (fg, bg) = theme::provider_colors(prov);
            ui.painter().rect(
                b_rect,
                CornerRadius::same(4),
                bg,
                Stroke::new(1.0_f32, fg.linear_multiply(0.45)),
                StrokeKind::Inside,
            );
            ui.painter().text(
                b_rect.center(),
                Align2::CENTER_CENTER,
                tag,
                FontId::new(8.8, FontFamily::Proportional),
                fg,
            );
            badge_right = b_rect.left() - 4.0;
        };

        if has_proton {
            paint_mini_badge(Provider::Proton);
        }
        if has_pia {
            paint_mini_badge(Provider::Pia);
        }
        if has_mv {
            paint_mini_badge(Provider::Mullvad);
        }

        let name_font = FontId::new(13.0, FontFamily::Proportional);
        let max_name_w = (badge_right - (draw_rect.left() + 12.0) - 4.0).max(40.0);
        let display_name = truncate_with_ellipsis(ui.painter(), name, &name_font, max_name_w);
        ui.painter().text(
            Pos2::new(draw_rect.left() + 12.0, draw_rect.center().y),
            Align2::LEFT_CENTER,
            display_name,
            name_font,
            TEXT_PRIMARY,
        );

        if exp_hover_t > 0.01 {
            let pill = Rect::from_center_size(
                Pos2::new(exp_rect.center().x, draw_rect.center().y),
                Vec2::new(24.0, 24.0),
            );
            ui.painter().rect_filled(
                pill,
                CornerRadius::same(6),
                with_alpha(TEXT_SECONDARY, (exp_hover_t * 26.0) as u8),
            );
        }
        paint_chevron(
            ui.painter(),
            Pos2::new(exp_rect.center().x, draw_rect.center().y),
            4.5,
            open_t,
            lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t.max(exp_hover_t)),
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
    has_proton: bool,
    count: usize,
    ping_ms: Option<u32>,
    expanded: bool,
) -> (bool, bool) {
    let indent = 12.0;
    let (outer, _) = ui.allocate_exact_size(Vec2::new(full_width, 32.0), Sense::hover());
    let rect = Rect::from_min_max(Pos2::new(outer.left() + indent, outer.top()), outer.max);

    let exp_w = 32.0;
    let main_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right() - exp_w, rect.bottom()));
    let exp_rect = Rect::from_min_max(Pos2::new(rect.right() - exp_w, rect.top()), rect.max);

    let main_resp = ui
        .interact(main_rect, ui.id().with(("city_m", city_key)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let exp_resp = ui
        .interact(exp_rect, ui.id().with(("city_e", city_key)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hovered = main_resp.hovered() || exp_resp.hovered();
        let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            main_resp.id.with("h"),
            hovered,
            0.14,
        ));
        let exp_hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            exp_resp.id.with("eh"),
            exp_resp.hovered(),
            0.12,
        ));
        let down = main_resp.is_pointer_button_down_on() || exp_resp.is_pointer_button_down_on();
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            main_resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.14 },
        ));
        let open_t = ease_in_out_cubic(ui.ctx().animate_bool_with_time(
            exp_resp.id.with("open"),
            expanded,
            0.18,
        ));

        let draw_rect = Rect::from_center_size(
            rect.center(),
            Vec2::new(
                rect.width() * (1.0 - 0.008 * press_t),
                rect.height() * (1.0 - 0.03 * press_t),
            ),
        );

        let bg = lerp_color(
            lerp_color(Color32::from_rgb(14, 16, 22), BG_HOVER, hover_t),
            Color32::from_rgb(35, 40, 54),
            press_t,
        );
        ui.painter()
            .rect_filled(draw_rect, CornerRadius::same(7), bg);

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
                draw_rect.center().y - count_galley.size().y * 0.5,
            ),
            count_galley.clone(),
            TEXT_DIM,
        );

        let mut right_edge = count_right - count_galley.size().x - 8.0;
        if let Some(ms) = ping_ms {
            right_edge = paint_ping_badge(ui.painter(), right_edge, draw_rect.center().y, ms) - 8.0;
        }
        let mut dot_x = right_edge - 2.0;
        if has_proton {
            ui.painter()
                .circle_filled(Pos2::new(dot_x, draw_rect.center().y), 2.8, PROTON_FG);
            dot_x -= 9.0;
        }
        if has_pia {
            ui.painter()
                .circle_filled(Pos2::new(dot_x, draw_rect.center().y), 2.8, PIA_FG);
            dot_x -= 9.0;
        }
        if has_mv {
            ui.painter()
                .circle_filled(Pos2::new(dot_x, draw_rect.center().y), 2.8, MULLVAD_FG);
            dot_x -= 9.0;
        }

        let city_font = FontId::new(12.2, FontFamily::Proportional);
        let max_city_w = (dot_x - (draw_rect.left() + 10.0) - 6.0).max(40.0);
        let display_city = truncate_with_ellipsis(ui.painter(), city, &city_font, max_city_w);
        ui.painter().text(
            Pos2::new(draw_rect.left() + 10.0, draw_rect.center().y),
            Align2::LEFT_CENTER,
            display_city,
            city_font,
            TEXT_PRIMARY,
        );

        if exp_hover_t > 0.01 {
            let pill = Rect::from_center_size(
                Pos2::new(exp_rect.center().x, draw_rect.center().y),
                Vec2::new(22.0, 22.0),
            );
            ui.painter().rect_filled(
                pill,
                CornerRadius::same(6),
                with_alpha(TEXT_SECONDARY, (exp_hover_t * 24.0) as u8),
            );
        }
        paint_chevron(
            ui.painter(),
            Pos2::new(exp_rect.center().x, draw_rect.center().y),
            4.2,
            open_t,
            lerp_color(TEXT_DIM, TEXT_PRIMARY, hover_t.max(exp_hover_t)),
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
    ping_ms: Option<u32>,
    accent: Color32,
) -> (bool, bool) {
    let (outer, _) = ui.allocate_exact_size(Vec2::new(full_width, 32.0), Sense::hover());
    let rect = Rect::from_min_max(Pos2::new(outer.left() + indent, outer.top()), outer.max);

    let star_w = 28.0;
    let star_rect = Rect::from_min_max(Pos2::new(rect.right() - star_w, rect.top()), rect.max);
    let main_rect = Rect::from_min_max(rect.min, Pos2::new(star_rect.left(), rect.bottom()));

    let main_resp = ui
        .interact(
            main_rect,
            ui.id().with(("relay_m", &relay.id)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let star_resp = ui
        .interact(
            star_rect,
            ui.id().with(("relay_s", &relay.id)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let hover_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            main_resp.id.with("h"),
            main_resp.hovered() || star_resp.hovered(),
            0.14,
        ));
        let main_down = main_resp.is_pointer_button_down_on();
        let main_press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            main_resp.id.with("p"),
            main_down,
            if main_down { 0.06 } else { 0.14 },
        ));

        let draw_rect = Rect::from_center_size(
            rect.center(),
            Vec2::new(
                rect.width() * (1.0 - 0.008 * main_press_t),
                rect.height() * (1.0 - 0.03 * main_press_t),
            ),
        );

        let base_bg = if is_selected {
            with_alpha(accent, 28)
        } else {
            Color32::from_rgb(13, 15, 21)
        };
        let bg = lerp_color(
            lerp_color(base_bg, BG_HOVER, hover_t * 0.78),
            Color32::from_rgb(35, 40, 54),
            main_press_t * 0.85,
        );
        let border = if is_selected {
            accent.linear_multiply(0.55)
        } else {
            lerp_color(
                Color32::TRANSPARENT,
                BORDER_SUBTLE,
                hover_t.max(main_press_t),
            )
        };

        ui.painter().rect(
            draw_rect,
            CornerRadius::same(7),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let (p_fg, p_bg) = theme::provider_colors(relay.provider);
        let badge_w = if relay.provider.short_tag().len() <= 2 {
            28.0
        } else {
            32.0
        };
        let badge_rect = Rect::from_center_size(
            Pos2::new(draw_rect.left() + 8.0 + badge_w * 0.5, draw_rect.center().y),
            Vec2::new(badge_w, 18.0),
        );
        paint_provider_badge_at(ui.painter(), badge_rect, relay.provider, p_fg, p_bg);

        let mut right_cursor = star_rect.left() - 4.0;
        if let Some(ms) = ping_ms {
            right_cursor =
                paint_ping_badge(ui.painter(), right_cursor, draw_rect.center().y, ms) - 7.0;
        }
        let paint_tag = |right_x: &mut f32, tag: &str, color: Color32| {
            let tw = (tag.len() as f32 * 6.0 + 10.0).max(24.0);
            let tr = Rect::from_center_size(
                Pos2::new(*right_x - tw * 0.5, draw_rect.center().y),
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
            paint_tag(&mut right_cursor, "Owned", MULLVAD_FG);
        }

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
            Pos2::new(label_left, draw_rect.center().y),
            Align2::LEFT_CENTER,
            display_text,
            label_font,
            TEXT_PRIMARY,
        );

        let star_hover = ease_out_quint(ui.ctx().animate_bool_with_time(
            star_resp.id.with("h"),
            star_resp.hovered(),
            0.12,
        ));
        let star_down = star_resp.is_pointer_button_down_on();
        let star_press = ease_out_quint(ui.ctx().animate_bool_with_time(
            star_resp.id.with("p"),
            star_down,
            if star_down { 0.06 } else { 0.14 },
        ));
        let star_center = Pos2::new(star_rect.center().x, draw_rect.center().y);
        if star_hover > 0.01 || star_press > 0.01 {
            let pill_size = Vec2::splat(22.0 * (1.0 - 0.06 * star_press));
            ui.painter().rect_filled(
                Rect::from_center_size(star_center, pill_size),
                CornerRadius::same(6),
                with_alpha(MULLVAD_FG, ((star_hover * 26.0) + (star_press * 18.0)) as u8),
            );
        }
        let star_color = if is_fav {
            MULLVAD_FG
        } else {
            lerp_color(TEXT_DIM, MULLVAD_FG, star_hover.max(star_press))
        };
        let star_r = 5.8 * (1.0 + 0.08 * star_hover - 0.14 * star_press);
        paint_star_icon(ui.painter(), star_center, star_r, is_fav, star_color);
    }

    (main_resp.clicked(), star_resp.clicked())
}
