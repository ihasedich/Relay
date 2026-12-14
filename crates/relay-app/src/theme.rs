use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use relay_core::{AccentTheme, BackgroundStyle, Provider};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

// Obsidian / Carbon Black-ish Palette (crisp contrast on deep obsidian)
pub const BG_BASE: Color32 = Color32::from_rgb(10, 11, 14); // #0A0B0E
pub const BG_HEADER: Color32 = Color32::from_rgb(13, 15, 20); // #0D0F14
pub const BG_CARD: Color32 = Color32::from_rgb(17, 19, 26); // #11131A
pub const BG_CARD_ALT: Color32 = Color32::from_rgb(23, 26, 35); // #171A23
pub const BG_HOVER: Color32 = Color32::from_rgb(30, 34, 46); // #1E222E
pub const BG_INPUT: Color32 = Color32::from_rgb(12, 14, 19); // #0C0E13

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(31, 35, 48); // #1F2330
pub const BORDER_STRONG: Color32 = Color32::from_rgb(52, 59, 80); // #343B50

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(242, 244, 248); // #F2F4F8
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 156, 178); // #949CB2
pub const TEXT_DIM: Color32 = Color32::from_rgb(92, 99, 120); // #5C6378

pub const ACCENT_SECURED: Color32 = Color32::from_rgb(44, 200, 115); // #2CC873
pub const ACCENT_SECURED_BG: Color32 = Color32::from_rgb(18, 46, 32);
pub const ACCENT_UNSECURED: Color32 = Color32::from_rgb(228, 86, 86); // #E45656
pub const ACCENT_UNSECURED_BG: Color32 = Color32::from_rgb(52, 20, 24);
pub const ACCENT_CONNECTING: Color32 = Color32::from_rgb(234, 170, 58); // #EAAA3A

// Tasteful provider accents on obsidian
pub const MULLVAD_FG: Color32 = Color32::from_rgb(230, 182, 84); // Warm Mullvad gold
pub const MULLVAD_BG: Color32 = Color32::from_rgb(40, 33, 19);
pub const PIA_FG: Color32 = Color32::from_rgb(66, 210, 130); // Crisp PIA emerald
pub const PIA_BG: Color32 = Color32::from_rgb(17, 40, 29);

pub fn accent_color(theme: AccentTheme) -> Color32 {
    match theme {
        AccentTheme::Emerald => Color32::from_rgb(44, 200, 115),
        AccentTheme::OceanBlue => Color32::from_rgb(68, 156, 248),
        AccentTheme::MullvadGold => Color32::from_rgb(232, 184, 78),
        AccentTheme::Violet => Color32::from_rgb(156, 118, 245),
        AccentTheme::Crimson => Color32::from_rgb(232, 96, 116),
    }
}

pub fn provider_colors(provider: Provider) -> (Color32, Color32) {
    match provider {
        Provider::Mullvad => (MULLVAD_FG, MULLVAD_BG),
        Provider::Pia => (PIA_FG, PIA_BG),
    }
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t).round() as u8,
    )
}

pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

/// Strong ease-out curve approximating `cubic-bezier(0.23, 1, 0.32, 1)` for crisp UI response.
#[inline]
pub fn ease_out_quint(t: f32) -> f32 {
    let x = 1.0 - t.clamp(0.0, 1.0);
    1.0 - x * x * x * x * x
}

/// Smooth ease-in-out cubic for on-screen spatial morphing (toggles, chevrons).
#[inline]
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

/// Horizontally centers a column of exact width `content_w` inside `ui` using pure `f32` spacing.
/// Unlike `egui::Margin { left: side_pad as i8, .. }`, this never saturates at 127px on wide
/// or maximized windows, keeping content pixel-centered at every viewport width.
pub fn centered_column<R>(
    ui: &mut Ui,
    content_w: f32,
    top: f32,
    bottom: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let avail_w = ui.available_width();
    let clamped_w = content_w.min(avail_w.max(0.0));
    let side_pad = ((avail_w - clamped_w) * 0.5).max(0.0);
    let orig_spacing = ui.spacing().item_spacing;

    if top > 0.0 {
        ui.add_space(top);
    }

    let result = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if side_pad > 0.0 {
                ui.add_space(side_pad);
            }
            ui.allocate_ui_with_layout(
                Vec2::new(clamped_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.spacing_mut().item_spacing = orig_spacing;
                    ui.set_width(clamped_w);
                    add_contents(ui)
                },
            )
            .inner
        })
        .inner;

    if bottom > 0.0 {
        ui.add_space(bottom);
    }

    result
}

/// Calm sentence-case section heading (`apple-design`: hierarchy via weight + tone, not ALL CAPS).
pub fn section_heading(ui: &mut Ui, title: &str) {
    ui.label(
        egui::RichText::new(title)
            .size(12.0)
            .strong()
            .color(TEXT_SECONDARY),
    );
}

pub fn apply_obsidian_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 8.0);
    style.spacing.scroll.floating = true;
    style.spacing.scroll.bar_width = 5.0;
    style.spacing.scroll.floating_width = 3.5;
    style.spacing.scroll.floating_allocated_width = 0.0;
    style.spacing.scroll.bar_outer_margin = 3.0;
    style.spacing.scroll.bar_inner_margin = 4.0;
    style.spacing.scroll.foreground_color = false;
    style.animation_time = 0.16;

    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT_PRIMARY);
    v.panel_fill = BG_BASE;
    v.window_fill = BG_CARD;
    v.extreme_bg_color = BG_INPUT;
    v.faint_bg_color = BG_CARD;
    v.code_bg_color = BG_INPUT;
    v.selection.bg_fill = Color32::from_rgb(44, 62, 92);
    v.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(120, 155, 220));

    v.widgets.noninteractive.bg_fill = BG_CARD;
    v.widgets.noninteractive.weak_bg_fill = BG_CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(8);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    v.widgets.inactive.bg_fill = BG_CARD_ALT;
    v.widgets.inactive.weak_bg_fill = BG_CARD_ALT;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.inactive.corner_radius = CornerRadius::same(8);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.widgets.hovered.corner_radius = CornerRadius::same(8);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    v.widgets.active.bg_fill = Color32::from_rgb(36, 41, 56);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(36, 41, 56);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(80, 92, 120));
    v.widgets.active.corner_radius = CornerRadius::same(8);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);

    style.visuals = v;
    ctx.set_style(style);
}

/// Renders a sleek dark obsidian card frame.
pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14))
}

/// Truncates `text` cleanly with `...` so it fits within `max_width` without clipping mid-letter.
pub fn truncate_with_ellipsis(
    painter: &egui::Painter,
    text: &str,
    font: &FontId,
    max_width: f32,
) -> String {
    if max_width <= 12.0 {
        return String::new();
    }
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), TEXT_PRIMARY);
    if full.size().x <= max_width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "...";
        let w = painter
            .layout_no_wrap(candidate, font.clone(), TEXT_PRIMARY)
            .size()
            .x;
        if w <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "...".to_string()
    } else {
        chars[..lo].iter().collect::<String>() + "..."
    }
}

/// Vertically centers a borderless single-line `TextEdit` inside `outer_rect` using exact font metrics.
/// Uses zero internal TextEdit margins so text & caret sit dead-center inside the pill container.
/// Returns `(response, enter_pressed)`.
#[allow(clippy::too_many_arguments)]
pub fn add_centered_singleline(
    ui: &mut Ui,
    outer_rect: Rect,
    left_pad: f32,
    right_pad: f32,
    id: egui::Id,
    value: &mut String,
    hint: &str,
    font: FontId,
    password: bool,
) -> (Response, bool) {
    let row_h = ui.fonts(|f| f.row_height(&font));
    let x_min = outer_rect.left() + left_pad;
    let x_max = (outer_rect.right() - right_pad).max(x_min + 24.0);
    let hit_rect = Rect::from_min_max(
        Pos2::new(x_min, outer_rect.top()),
        Pos2::new(x_max, outer_rect.bottom()),
    );
    let y_min = (outer_rect.center().y - row_h * 0.5)
        .clamp(outer_rect.top(), (outer_rect.bottom() - row_h).max(outer_rect.top()));
    let text_rect = Rect::from_min_size(Pos2::new(x_min, y_min), Vec2::new(x_max - x_min, row_h));

    // Clicking anywhere in the full vertical span of the input pill focuses the text box
    let bg_hit = ui.interact(hit_rect, id.with("hit_bg"), Sense::click());
    if bg_hit.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }

    let mut out_resp = None;
    let mut enter = false;
    ui.allocate_new_ui(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            let mut edit = egui::TextEdit::singleline(value)
                .id(id)
                .hint_text(hint)
                .font(font)
                .margin(egui::Margin::ZERO)
                .vertical_align(Align::Center)
                .frame(false)
                .desired_width(text_rect.width());
            if password {
                edit = edit.password(true);
            }
            let resp = ui.add_sized(text_rect.size(), edit);
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                enter = true;
            }
            out_resp = Some(resp);
        },
    );

    (out_resp.unwrap(), enter)
}

/// Renders either a monospace IP address or a sleek row of privacy dots (`●●●.●●●.●●●.●●●`)
/// drawn with crisp vector circles (zero Unicode tofu risk).
pub fn ip_or_dots(ui: &mut Ui, value: &str, hidden: bool, font_size: f32, color: Color32) {
    if !hidden {
        ui.label(
            egui::RichText::new(value)
                .size(font_size)
                .monospace()
                .color(color),
        );
        return;
    }

    let has_port = value.contains(':');
    let groups = 4;
    let dot_r = (font_size * 0.19).clamp(1.8, 2.5);
    let dot_step = dot_r * 2.7;
    let sep_w = 5.5;
    let group_w = dot_step * 2.0 + dot_r * 2.0;
    let base_w = groups as f32 * group_w + (groups - 1) as f32 * sep_w;
    let port_w = if has_port { 28.0 } else { 0.0 };
    let total_w = base_w + port_w;
    let h = (font_size + 4.0).max(14.0);

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let mut x = rect.left() + dot_r;
        let cy = rect.center().y;
        let dot_col = with_alpha(color, 185);
        for g in 0..groups {
            for d in 0..3 {
                ui.painter()
                    .circle_filled(Pos2::new(x + d as f32 * dot_step, cy), dot_r, dot_col);
            }
            x += dot_step * 2.0 + dot_r;
            if g + 1 < groups {
                ui.painter().circle_filled(
                    Pos2::new(x + sep_w * 0.5, cy + dot_r * 0.9),
                    1.0,
                    TEXT_DIM,
                );
                x += sep_w + dot_r;
            }
        }
        if has_port {
            ui.painter().text(
                Pos2::new(x + 3.0, cy),
                Align2::LEFT_CENTER,
                ":",
                FontId::monospace(font_size * 0.9),
                TEXT_DIM,
            );
            let px = x + 10.0;
            for d in 0..3 {
                ui.painter().circle_filled(
                    Pos2::new(px + d as f32 * dot_step, cy),
                    dot_r * 0.9,
                    TEXT_DIM,
                );
            }
        }
    }
    resp.on_hover_text("IP hidden (click eye icon to reveal)");
}

/// Full-width primary pill button with ease-out hover & tactile scale(0.975) active press feedback.
pub fn primary_action_button(
    ui: &mut Ui,
    label: &str,
    fill: Color32,
    text_color: Color32,
    enabled: bool,
) -> Response {
    let desired = Vec2::new(ui.available_width(), 44.0);
    let (rect, resp) = ui.allocate_exact_size(
        desired,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );

    if ui.is_rect_visible(rect) {
        let hover_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), enabled && resp.hovered(), 0.14),
        );
        let down = enabled && resp.is_pointer_button_down_on();
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.15 },
        ));

        let bg = if !enabled {
            Color32::from_rgb(26, 29, 38)
        } else {
            let hovered = lerp_color(fill, lighten(fill, 1.10), hover_t);
            lerp_color(hovered, darken(fill, 0.86), press_t)
        };
        let fg = if enabled { text_color } else { TEXT_DIM };

        let scale = 1.0 - 0.025 * press_t;
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
        ui.painter()
            .rect_filled(draw_rect, CornerRadius::same(10), bg);
        ui.painter().text(
            draw_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(14.5, FontFamily::Proportional),
            fg,
        );
    }

    resp
}

/// Compact dark secondary button with ease-out hover & tactile press feedback.
pub fn subtle_button(ui: &mut Ui, label: &str, width: Option<f32>) -> Response {
    let w = width.unwrap_or(ui.available_width());
    let desired = Vec2::new(w, 34.0);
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
            lerp_color(BG_CARD_ALT, BG_HOVER, hover_t),
            Color32::from_rgb(36, 41, 56),
            press_t,
        );
        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);

        let scale = 1.0 - 0.028 * press_t;
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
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
            FontId::new(12.5, FontFamily::Proportional),
            TEXT_PRIMARY,
        );
    }
    resp
}

/// Secondary button with a crisp vector right-arrow icon and tactile press feedback.
pub fn subtle_arrow_button(ui: &mut Ui, label: &str, width: f32) -> Response {
    let desired = Vec2::new(width, 32.0);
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
        let bg = lerp_color(BG_CARD_ALT, BG_HOVER, hover_t);
        let border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);

        let scale = 1.0 - 0.028 * press_t;
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(8),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );

        let font = FontId::new(12.0, FontFamily::Proportional);
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), font, TEXT_PRIMARY);
        let icon_w = 10.0;
        let gap = 6.0;
        let total_w = galley.size().x + gap + icon_w;
        let start_x = draw_rect.center().x - total_w * 0.5;
        let text_pos = Pos2::new(start_x, draw_rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, TEXT_PRIMARY);

        let arrow_center = Pos2::new(
            start_x + total_w - icon_w * 0.5 + hover_t * 2.0,
            draw_rect.center().y,
        );
        paint_arrow_right(ui.painter(), arrow_center, 4.5, TEXT_PRIMARY);
    }
    resp
}

/// Crisp vector Back button (`<- Back`) with ease-out arrow nudge & tactile press feedback.
pub fn back_button(ui: &mut Ui) -> Response {
    let desired = Vec2::new(66.0, 28.0);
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
        let bg = lerp_color(Color32::TRANSPARENT, BG_HOVER, hover_t);
        let fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t);
        let scale = 1.0 - 0.03 * press_t;
        let draw_rect = Rect::from_center_size(rect.center(), rect.size() * scale);
        if hover_t > 0.01 {
            ui.painter()
                .rect_filled(draw_rect, CornerRadius::same(7), bg);
        }
        let arrow_center = Pos2::new(draw_rect.left() + 13.0 - hover_t * 2.0, draw_rect.center().y);
        paint_arrow_left(ui.painter(), arrow_center, 4.8, fg);
        ui.painter().text(
            Pos2::new(draw_rect.left() + 24.0, draw_rect.center().y),
            Align2::LEFT_CENTER,
            "Back",
            FontId::new(12.5, FontFamily::Proportional),
            fg,
        );
    }
    resp
}

/// Compact pill badge identifying a VPN provider (`MV` or `PIA`).
pub fn provider_badge(ui: &mut Ui, provider: Provider) {
    let (fg, bg) = provider_colors(provider);
    let text = provider.short_tag();
    let w = if text.len() <= 2 { 28.0 } else { 32.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 18.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_provider_badge_at(ui.painter(), rect, provider, fg, bg);
    }
}

pub fn paint_provider_badge_at(
    painter: &egui::Painter,
    rect: Rect,
    provider: Provider,
    fg: Color32,
    bg: Color32,
) {
    painter.rect(
        rect,
        CornerRadius::same(5),
        bg,
        Stroke::new(1.0_f32, fg.linear_multiply(0.45)),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        provider.short_tag(),
        FontId::new(10.0, FontFamily::Proportional),
        fg,
    );
}

/// Minimalist rounded toggle switch with smooth animation and custom accent color.
pub fn toggle_switch_colored(ui: &mut Ui, on: &mut bool, accent: Color32) -> Response {
    let desired = Vec2::new(40.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let how_on = ease_in_out_cubic(ui.ctx().animate_bool_with_time(resp.id, *on, 0.16));
        let hover_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            resp.is_pointer_button_down_on(),
            0.07,
        ));

        let off_bg = lerp_color(
            Color32::from_rgb(34, 38, 52),
            Color32::from_rgb(44, 49, 66),
            hover_t,
        );
        let bg = lerp_color(off_bg, accent, how_on);
        let radius = rect.height() * 0.5;
        ui.painter()
            .rect_filled(rect, CornerRadius::same(radius as u8), bg);
        let knob_r = radius - 3.0;
        let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let stretch = press_t * 2.4;
        let knob_rect = Rect::from_center_size(
            Pos2::new(knob_x, rect.center().y),
            Vec2::new(knob_r * 2.0 + stretch, knob_r * 2.0),
        );
        ui.painter()
            .rect_filled(knob_rect, CornerRadius::same(knob_r as u8), Color32::WHITE);
    }
    resp
}

// ============================================================================
// Customizable Obsidian Dashboard Backgrounds (World Map / Ambient / Topo / Flat)
// ============================================================================

/// GPU-interpolated smooth radial gradient mesh with ZERO concentric alpha banding.
fn paint_smooth_radial_glow(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
    center_alpha: f32,
    falloff_power: f32,
) {
    if radius <= 1.0 || center_alpha <= 0.5 {
        return;
    }
    const SEGMENTS: usize = 48;
    const RINGS: &[f32] = &[0.16, 0.34, 0.54, 0.74, 0.90, 1.0];

    let mut mesh = egui::Mesh::default();
    let c0 = with_alpha(color, center_alpha.clamp(0.0, 255.0) as u8);
    mesh.colored_vertex(center, c0);

    for &t in RINGS {
        let a = ((1.0 - t).powf(falloff_power) * center_alpha).clamp(0.0, 255.0) as u8;
        let col = with_alpha(color, a);
        let r = radius * t;
        for s in 0..SEGMENTS {
            let ang = (s as f32 / SEGMENTS as f32) * TAU;
            mesh.colored_vertex(
                Pos2::new(center.x + ang.cos() * r, center.y + ang.sin() * r),
                col,
            );
        }
    }

    // Inner fan (center -> ring 0)
    for s in 0..SEGMENTS {
        let next = (s + 1) % SEGMENTS;
        mesh.add_triangle(0, 1 + s as u32, 1 + next as u32);
    }

    // Outer ring quads
    for ring_idx in 0..(RINGS.len() - 1) {
        let inner_base = 1 + (ring_idx * SEGMENTS) as u32;
        let outer_base = 1 + ((ring_idx + 1) * SEGMENTS) as u32;
        for s in 0..SEGMENTS {
            let next = ((s + 1) % SEGMENTS) as u32;
            let cur = s as u32;
            mesh.add_triangle(inner_base + cur, outer_base + cur, outer_base + next);
            mesh.add_triangle(inner_base + cur, outer_base + next, inner_base + next);
        }
    }

    painter.add(egui::Shape::mesh(mesh));
}

/// Paints the stylized obsidian background behind the Dashboard hero canvas.
/// `shield_center` is the exact pixel center of the dashboard shield emblem so rings
/// and radial glows align with 0.0px drift at every window size and connection state.
#[allow(clippy::too_many_arguments)]
pub fn paint_dashboard_background(
    painter: &egui::Painter,
    rect: Rect,
    shield_center: Pos2,
    style: BackgroundStyle,
    accent: Color32,
    connected: bool,
    relay_coords: Option<(f64, f64)>,
    time: f64,
) {
    let clipped = painter.with_clip_rect(rect);

    match style {
        BackgroundStyle::PureObsidian => {}
        BackgroundStyle::AmbientMesh => {
            paint_ambient_mesh(&clipped, rect, shield_center, accent, connected);
        }
        BackgroundStyle::TopoGrid => {
            paint_topo_grid(&clipped, rect, shield_center, accent, connected);
        }
        BackgroundStyle::WorldMap => {
            paint_world_map_bg(
                &clipped,
                rect,
                shield_center,
                accent,
                connected,
                relay_coords,
                time,
            );
        }
    }
}

fn paint_ambient_mesh(
    painter: &egui::Painter,
    rect: Rect,
    shield_center: Pos2,
    accent: Color32,
    connected: bool,
) {
    let glow = if connected {
        accent
    } else {
        Color32::from_rgb(76, 98, 156)
    };

    let primary_r = rect.width().max(rect.height()) * 0.52;
    paint_smooth_radial_glow(
        painter,
        shield_center,
        primary_r,
        glow,
        if connected { 58.0 } else { 32.0 },
        2.3,
    );

    // Subtle secondary cool depth glow at bottom-right
    let c2 = Pos2::new(
        rect.right() - rect.width() * 0.14,
        rect.bottom() - rect.height() * 0.12,
    );
    paint_smooth_radial_glow(
        painter,
        c2,
        primary_r * 0.55,
        Color32::from_rgb(56, 80, 146),
        26.0,
        2.1,
    );
}

fn paint_topo_grid(
    painter: &egui::Painter,
    rect: Rect,
    shield_center: Pos2,
    accent: Color32,
    connected: bool,
) {
    let tint = if connected {
        accent
    } else {
        Color32::from_rgb(92, 112, 158)
    };

    // 1. Silky vertex-interpolated glow dead-centered on the shield (zero concentric banding!)
    let glow_r = rect.width().min(rect.height()).clamp(220.0, 380.0) * 0.72;
    paint_smooth_radial_glow(
        painter,
        shield_center,
        glow_r,
        tint,
        if connected { 52.0 } else { 24.0 },
        2.4,
    );

    // 2. Symmetric micro-dot matrix anchored to `shield_center` with smooth radial edge fade
    let step = 24.0_f32;
    let max_fade_r = rect.width().max(rect.height()) * 0.58;
    let first_col = ((rect.left() - shield_center.x) / step).floor() as i32;
    let last_col = ((rect.right() - shield_center.x) / step).ceil() as i32;
    let first_row = ((rect.top() - shield_center.y) / step).floor() as i32;
    let last_row = ((rect.bottom() - shield_center.y) / step).ceil() as i32;

    for row in first_row..=last_row {
        let y = shield_center.y + row as f32 * step;
        if y < rect.top() + 4.0 || y > rect.bottom() - 4.0 {
            continue;
        }
        for col in first_col..=last_col {
            let x = shield_center.x + col as f32 * step;
            if x < rect.left() + 4.0 || x > rect.right() - 4.0 {
                continue;
            }
            let dist = ((x - shield_center.x).hypot(y - shield_center.y)).max(0.0);
            // Keep dots clear of the immediate medallion area, fade gently toward viewport edges
            if dist < 58.0 {
                continue;
            }
            let edge_fade = (1.0 - (dist / max_fade_r).powf(1.6)).clamp(0.0, 1.0);
            let inner_fade = ((dist - 58.0) / 36.0).clamp(0.0, 1.0);
            let alpha = (edge_fade * inner_fade * 34.0) as u8;
            if alpha >= 4 {
                let col_c = if connected && dist < 190.0 {
                    lerp_color(Color32::from_rgb(92, 106, 140), tint, 0.35)
                } else {
                    Color32::from_rgb(92, 106, 140)
                };
                painter.circle_filled(Pos2::new(x, y), 1.0, with_alpha(col_c, alpha));
            }
        }
    }

    // 3. Four crisp hairline radar rings starting cleanly outside the shield emblem, dead-centered
    const RADII: [f32; 4] = [78.0, 138.0, 210.0, 294.0];
    const ALPHAS: [u8; 4] = [28, 19, 12, 7];
    for (&r, &base_a) in RADII.iter().zip(ALPHAS.iter()) {
        let a = if connected {
            base_a
        } else {
            (base_a as f32 * 0.72) as u8
        };
        painter.circle_stroke(shield_center, r, Stroke::new(1.0_f32, with_alpha(tint, a)));
    }

    // 4. Delicate 6px cardinal instrument ticks (N / S / E / W) on the second ring (r = 134px)
    let tick_r = RADII[1];
    let tick_len = 6.0;
    let tick_stroke = Stroke::new(
        1.0_f32,
        with_alpha(tint, if connected { 52 } else { 32 }),
    );
    for (dx, dy) in [(1.0_f32, 0.0_f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let p1 = Pos2::new(
            shield_center.x + dx * (tick_r - tick_len * 0.5),
            shield_center.y + dy * (tick_r - tick_len * 0.5),
        );
        let p2 = Pos2::new(
            shield_center.x + dx * (tick_r + tick_len * 0.5),
            shield_center.y + dy * (tick_r + tick_len * 0.5),
        );
        painter.line_segment([p1, p2], tick_stroke);
    }
}

/// Triangulates a simple (possibly concave) 2D polygon via ear-clipping so semi-transparent fills
/// never overlap or cut across bays/peninsulas.
fn fill_simple_polygon(painter: &egui::Painter, pts: &[Pos2], fill: Color32) {
    if pts.len() < 3 {
        return;
    }
    let cross = |a: Pos2, b: Pos2, c: Pos2| -> f32 {
        (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
    };
    let point_in_tri = |p: Pos2, a: Pos2, b: Pos2, c: Pos2| -> bool {
        let c1 = cross(a, b, p);
        let c2 = cross(b, c, p);
        let c3 = cross(c, a, p);
        let has_neg = (c1 < 0.0) || (c2 < 0.0) || (c3 < 0.0);
        let has_pos = (c1 > 0.0) || (c2 > 0.0) || (c3 > 0.0);
        !(has_neg && has_pos)
    };

    let mut area2 = 0.0_f32;
    for i in 0..pts.len() {
        let p = pts[i];
        let q = pts[(i + 1) % pts.len()];
        area2 += p.x * q.y - q.x * p.y;
    }
    let mut indices: Vec<usize> = if area2 >= 0.0 {
        (0..pts.len()).collect()
    } else {
        (0..pts.len()).rev().collect()
    };

    let mut mesh = egui::Mesh::default();
    let base_idx = mesh.vertices.len() as u32;
    for &p in pts {
        mesh.colored_vertex(p, fill);
    }

    let mut guard = indices.len() * indices.len() + 8;
    while indices.len() > 3 && guard > 0 {
        guard -= 1;
        let n = indices.len();
        let mut clipped = false;
        for i in 0..n {
            let prev = indices[(i + n - 1) % n];
            let curr = indices[i];
            let next = indices[(i + 1) % n];
            let (a, b, c) = (pts[prev], pts[curr], pts[next]);
            if cross(a, b, c) <= 1e-4 {
                continue;
            }
            let contains_other = indices
                .iter()
                .copied()
                .filter(|&k| k != prev && k != curr && k != next)
                .any(|k| point_in_tri(pts[k], a, b, c));
            if !contains_other {
                mesh.add_triangle(
                    base_idx + prev as u32,
                    base_idx + curr as u32,
                    base_idx + next as u32,
                );
                indices.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if indices.len() == 3 {
        mesh.add_triangle(
            base_idx + indices[0] as u32,
            base_idx + indices[1] as u32,
            base_idx + indices[2] as u32,
        );
    }
    if !mesh.indices.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Stylized dark obsidian vector World Map with subtle graticule + live server beacon.
#[allow(clippy::too_many_arguments)]
fn paint_world_map_bg(
    painter: &egui::Painter,
    rect: Rect,
    shield_center: Pos2,
    accent: Color32,
    connected: bool,
    relay_coords: Option<(f64, f64)>,
    time: f64,
) {
    let glow_tint = if connected {
        accent
    } else {
        Color32::from_rgb(68, 92, 148)
    };

    // Smooth atmospheric radial tint centered on the shield (zero banding)
    let bg_glow_r = rect.width().max(rect.height()) * 0.55;
    paint_smooth_radial_glow(
        painter,
        shield_center,
        bg_glow_r,
        glow_tint,
        if connected { 44.0 } else { 24.0 },
        2.3,
    );

    let (center_lon, center_lat, zoom) = if let Some((lat, lon)) = relay_coords {
        (lon as f32, (lat as f32).clamp(-35.0, 52.0) * 0.55 + 14.0, 1.45_f32)
    } else {
        (10.0_f32, 24.0_f32, 1.25_f32)
    };

    let scale = (rect.width().max(320.0) / 140.0) * zoom;
    let map_origin = Pos2::new(rect.center().x, rect.top() + rect.height() * 0.44);

    let project = |lon: f32, lat: f32| -> Pos2 {
        let mut dlon = lon - center_lon;
        while dlon > 180.0 {
            dlon -= 360.0;
        }
        while dlon < -180.0 {
            dlon += 360.0;
        }
        let dlat = lat - center_lat;
        Pos2::new(
            map_origin.x + dlon * scale * 0.85,
            map_origin.y - dlat * scale * 1.05,
        )
    };

    // Faint latitude / longitude graticule lines
    let grid_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(46, 54, 76, 26));
    for lat_i in (-60..=75).step_by(30) {
        let p1 = project(center_lon - 175.0, lat_i as f32);
        let p2 = project(center_lon + 175.0, lat_i as f32);
        painter.line_segment([p1, p2], grid_stroke);
    }
    for lon_i in (-180..=180).step_by(30) {
        let mut dlon = lon_i as f32 - center_lon;
        while dlon > 180.0 {
            dlon -= 360.0;
        }
        while dlon < -180.0 {
            dlon += 360.0;
        }
        let x = map_origin.x + dlon * scale * 0.85;
        if x >= rect.left() - 20.0 && x <= rect.right() + 20.0 {
            painter.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                grid_stroke,
            );
        }
    }

    // Stylized vector continent outlines (lon, lat) in clean obsidian slate
    const CONTINENTS: &[&[(f32, f32)]] = &[
        // North America
        &[
            (-166.0, 60.0), (-150.0, 70.0), (-125.0, 70.0), (-95.0, 68.0),
            (-78.0, 62.0), (-64.0, 58.0), (-54.0, 48.0), (-66.0, 44.0),
            (-75.0, 35.0), (-81.0, 25.0), (-85.0, 30.0), (-97.0, 26.0),
            (-90.0, 20.0), (-83.0, 10.0), (-78.0, 8.0), (-92.0, 14.0),
            (-105.0, 20.0), (-117.0, 32.0), (-124.0, 42.0), (-125.0, 50.0),
            (-138.0, 58.0), (-155.0, 57.0),
        ],
        // Greenland
        &[
            (-52.0, 60.0), (-42.0, 60.0), (-22.0, 70.0), (-18.0, 80.0),
            (-45.0, 82.0), (-62.0, 76.0), (-54.0, 67.0),
        ],
        // South America
        &[
            (-78.0, 9.0), (-62.0, 10.0), (-50.0, 1.0), (-35.0, -6.0),
            (-38.0, -14.0), (-42.0, -23.0), (-53.0, -33.0), (-65.0, -43.0),
            (-68.0, -54.0), (-74.0, -50.0), (-72.0, -35.0), (-70.0, -18.0),
            (-81.0, -5.0), (-79.0, 2.0),
        ],
        // Mainland Europe + Iberia + Italy + Balkans
        &[
            (-9.0, 37.0), (-9.0, 43.0), (-2.0, 43.0), (-4.0, 48.0),
            (2.0, 51.0), (8.0, 54.0), (14.0, 54.0), (20.0, 55.0),
            (28.0, 60.0), (40.0, 66.0), (58.0, 68.0), (60.0, 54.0),
            (46.0, 46.0), (38.0, 44.0), (29.0, 41.0), (24.0, 38.0),
            (20.0, 40.0), (16.0, 44.0), (13.0, 45.0), (16.0, 40.0),
            (12.0, 41.0), (8.0, 44.0), (3.0, 42.0), (-5.0, 36.0),
        ],
        // Scandinavia
        &[
            (5.0, 59.0), (10.0, 59.0), (13.0, 56.0), (19.0, 60.0),
            (21.0, 65.0), (28.0, 69.0), (30.0, 71.0), (18.0, 70.0),
            (10.0, 64.0),
        ],
        // UK & Ireland
        &[
            (-6.0, 50.0), (1.5, 51.0), (1.0, 53.0), (-2.0, 56.0),
            (-5.0, 58.5), (-7.0, 55.0), (-5.0, 52.0),
        ],
        // Africa
        &[
            (-17.0, 15.0), (-13.0, 28.0), (-6.0, 35.0), (10.0, 37.0),
            (25.0, 32.0), (33.0, 31.0), (43.0, 12.0), (51.0, 11.0),
            (41.0, -2.0), (40.0, -15.0), (33.0, -26.0), (20.0, -35.0),
            (15.0, -26.0), (12.0, -12.0), (9.0, 4.0), (-8.0, 5.0),
        ],
        // Asia + Middle East + India + SE Asia
        &[
            (27.0, 41.0), (36.0, 37.0), (35.0, 31.0), (44.0, 13.0),
            (59.0, 22.0), (50.0, 29.0), (66.0, 25.0), (73.0, 19.0),
            (77.0, 8.0), (81.0, 16.0), (89.0, 22.0), (98.0, 16.0),
            (101.0, 3.0), (104.0, 10.0), (109.0, 14.0), (108.0, 21.0),
            (120.0, 25.0), (122.0, 32.0), (120.0, 40.0), (129.0, 35.0),
            (131.0, 43.0), (141.0, 53.0), (160.0, 60.0), (175.0, 66.0),
            (140.0, 72.0), (105.0, 75.0), (72.0, 71.0), (58.0, 68.0),
            (60.0, 54.0), (46.0, 46.0), (38.0, 42.0),
        ],
        // Japan
        &[
            (130.0, 31.0), (136.0, 34.0), (141.0, 36.0), (142.0, 41.0),
            (145.0, 44.0), (140.0, 43.0), (137.0, 37.0), (131.0, 34.0),
        ],
        // Australia
        &[
            (114.0, -22.0), (123.0, -16.0), (136.0, -12.0), (142.0, -11.0),
            (153.0, -26.0), (150.0, -37.0), (138.0, -35.0), (125.0, -33.0),
            (115.0, -34.0),
        ],
        // New Zealand
        &[
            (167.0, -45.0), (173.0, -41.0), (178.0, -37.0), (175.0, -35.0),
            (172.0, -42.0), (168.0, -46.0),
        ],
    ];

    let land_fill = Color32::from_rgba_unmultiplied(24, 29, 44, 155);
    let land_stroke = Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(54, 64, 92, 115));

    for poly in CONTINENTS {
        let mut pts: Vec<Pos2> = Vec::with_capacity(poly.len() + 1);
        let mut wraps = false;
        let mut prev_x: Option<f32> = None;
        for &(lon, lat) in *poly {
            let p = project(lon, lat);
            if let Some(px) = prev_x {
                if (p.x - px).abs() > rect.width() * 0.9 {
                    wraps = true;
                }
            }
            prev_x = Some(p.x);
            pts.push(p);
        }
        if wraps || pts.len() < 3 {
            continue;
        }

        fill_simple_polygon(painter, &pts, land_fill);

        let mut closed = pts;
        closed.push(closed[0]);
        painter.add(egui::Shape::line(closed, land_stroke));
    }

    // Glowing live server location beacon on the map
    if let Some((lat, lon)) = relay_coords {
        let beacon = project(lon as f32, lat as f32);
        let beacon_col = if connected { accent } else { TEXT_SECONDARY };
        if connected {
            let pulse = ((time * 0.7) % 1.0) as f32;
            let ring_r = 6.0 + pulse * 26.0;
            let ring_a = ((1.0 - pulse).powf(1.5) * 110.0) as u8;
            painter.circle_stroke(
                beacon,
                ring_r,
                Stroke::new(1.3_f32, with_alpha(beacon_col, ring_a)),
            );
            painter.circle_filled(beacon, 10.0, with_alpha(beacon_col, 34));
            painter.circle_filled(beacon, 4.0, beacon_col);
        } else {
            painter.circle_filled(beacon, 7.0, with_alpha(beacon_col, 24));
            painter.circle_filled(beacon, 3.0, with_alpha(beacon_col, 140));
        }
    }

    // Smooth dark obsidian vignette behind the hero typography so labels stay crystal clear
    let vig_center = Pos2::new(shield_center.x, shield_center.y + 42.0);
    let vig_r = rect.width().min(rect.height()) * 0.56;
    paint_smooth_radial_glow(painter, vig_center, vig_r, BG_BASE, 165.0, 1.8);
}

// ============================================================================
// Crisp Custom Vector Icons (zero Unicode tofu fallback risk)
// ============================================================================

pub fn paint_shield_icon(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    stroke_color: Color32,
    fill_alpha: f32,
) {
    let r = size * 0.5;
    let pts = vec![
        Pos2::new(center.x, center.y - r),
        Pos2::new(center.x + r * 0.82, center.y - r * 0.58),
        Pos2::new(center.x + r * 0.72, center.y + r * 0.25),
        Pos2::new(center.x, center.y + r),
        Pos2::new(center.x - r * 0.72, center.y + r * 0.25),
        Pos2::new(center.x - r * 0.82, center.y - r * 0.58),
    ];
    let fill = with_alpha(stroke_color, (fill_alpha * 255.0) as u8);
    painter.add(egui::Shape::convex_polygon(
        pts,
        fill,
        Stroke::new(1.8_f32, stroke_color),
    ));
}

pub fn paint_arrow_left(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment(
        [
            Pos2::new(center.x + r, center.y),
            Pos2::new(center.x - r, center.y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - r, center.y),
            Pos2::new(center.x - r * 0.1, center.y - r * 0.85),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - r, center.y),
            Pos2::new(center.x - r * 0.1, center.y + r * 0.85),
        ],
        stroke,
    );
}

pub fn paint_arrow_right(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment(
        [
            Pos2::new(center.x - r, center.y),
            Pos2::new(center.x + r, center.y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + r, center.y),
            Pos2::new(center.x + r * 0.1, center.y - r * 0.85),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + r, center.y),
            Pos2::new(center.x + r * 0.1, center.y + r * 0.85),
        ],
        stroke,
    );
}

/// Animated chevron: `open_t = 0.0` points right (`>`), `open_t = 1.0` points down (`v`).
pub fn paint_chevron(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    open_t: f32,
    color: Color32,
) {
    let angle = open_t.clamp(0.0, 1.0) * FRAC_PI_2;
    let rot = |dx: f32, dy: f32| -> Pos2 {
        let (s, c) = angle.sin_cos();
        Pos2::new(center.x + dx * c - dy * s, center.y + dx * s + dy * c)
    };
    let p1 = rot(-size * 0.4, -size * 0.75);
    let p2 = rot(size * 0.45, 0.0);
    let p3 = rot(-size * 0.4, size * 0.75);
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment([p1, p2], stroke);
    painter.line_segment([p2, p3], stroke);
}

pub fn paint_search_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let lens_c = Pos2::new(center.x - r * 0.22, center.y - r * 0.22);
    let lens_r = r * 0.72;
    let stroke = Stroke::new(1.5_f32, color);
    painter.circle_stroke(lens_c, lens_r, stroke);
    let handle_start = Pos2::new(lens_c.x + lens_r * 0.72, lens_c.y + lens_r * 0.72);
    let handle_end = Pos2::new(center.x + r * 0.95, center.y + r * 0.95);
    painter.line_segment([handle_start, handle_end], stroke);
}

pub fn paint_close_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    painter.line_segment(
        [
            Pos2::new(center.x - r, center.y - r),
            Pos2::new(center.x + r, center.y + r),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + r, center.y - r),
            Pos2::new(center.x - r, center.y + r),
        ],
        stroke,
    );
}

/// Clean geometric 275° clockwise circular refresh icon with a crisp tangent triangular arrowhead.
pub fn paint_refresh_icon(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    angle_offset: f32,
    color: Color32,
) {
    let stroke = Stroke::new(1.65_f32, color);
    let segs = 20;
    let start = angle_offset + 0.55;
    let end = angle_offset + TAU - 0.85;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = start + (end - start) * (i as f32 / segs as f32);
        pts.push(Pos2::new(center.x + a.cos() * r, center.y + a.sin() * r));
    }
    painter.add(egui::Shape::line(pts, stroke));

    let (se, ce) = end.sin_cos();
    let tip_base = Pos2::new(center.x + ce * r, center.y + se * r);
    let tx = -se;
    let ty = ce;
    let nx = ce;
    let ny = se;

    let tip = Pos2::new(tip_base.x + tx * (r * 0.42), tip_base.y + ty * (r * 0.42));
    let outer = Pos2::new(
        tip_base.x - tx * (r * 0.24) + nx * (r * 0.44),
        tip_base.y - ty * (r * 0.24) + ny * (r * 0.44),
    );
    let inner = Pos2::new(
        tip_base.x - tx * (r * 0.24) - nx * (r * 0.40),
        tip_base.y - ty * (r * 0.24) - ny * (r * 0.40),
    );
    painter.add(egui::Shape::convex_polygon(
        vec![tip, outer, inner],
        color,
        Stroke::NONE,
    ));
}

/// Crisp vector Eye icon (for Hide / Reveal IP privacy toggle).
pub fn paint_eye_icon(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    hidden: bool,
    color: Color32,
) {
    let stroke = Stroke::new(1.4_f32, color);
    let segs = 10;
    let mut top = Vec::with_capacity(segs + 1);
    let mut bot = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let t = (i as f32 / segs as f32) * 2.0 - 1.0;
        let x = center.x + t * r;
        let arch = (1.0 - t * t) * (r * 0.62);
        top.push(Pos2::new(x, center.y - arch));
        bot.push(Pos2::new(x, center.y + arch));
    }
    painter.add(egui::Shape::line(top, stroke));
    painter.add(egui::Shape::line(bot, stroke));
    painter.circle_filled(center, r * 0.26, color);

    if hidden {
        painter.line_segment(
            [
                Pos2::new(center.x - r * 0.85, center.y + r * 0.72),
                Pos2::new(center.x + r * 0.85, center.y - r * 0.72),
            ],
            Stroke::new(1.5_f32, color),
        );
    }
}

/// Crisp vector split-tunnel branching icon.
pub fn paint_split_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment(
        [
            Pos2::new(center.x, center.y + r * 0.9),
            Pos2::new(center.x, center.y + r * 0.05),
        ],
        stroke,
    );
    let lt = Pos2::new(center.x - r * 0.75, center.y - r * 0.75);
    painter.line_segment([Pos2::new(center.x, center.y + r * 0.05), lt], stroke);
    painter.line_segment([lt, Pos2::new(lt.x + r * 0.45, lt.y)], stroke);
    painter.line_segment([lt, Pos2::new(lt.x, lt.y + r * 0.45)], stroke);

    let rt = Pos2::new(center.x + r * 0.75, center.y - r * 0.75);
    painter.line_segment([Pos2::new(center.x, center.y + r * 0.05), rt], stroke);
    painter.line_segment([rt, Pos2::new(rt.x - r * 0.45, rt.y)], stroke);
    painter.line_segment([rt, Pos2::new(rt.x, rt.y + r * 0.45)], stroke);
}

pub fn paint_gear_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    painter.circle_stroke(center, r * 0.56, stroke);
    painter.circle_filled(center, r * 0.18, color);
    let teeth = 8;
    for i in 0..teeth {
        let a = (i as f32 / teeth as f32) * TAU;
        let inner = Pos2::new(
            center.x + a.cos() * (r * 0.62),
            center.y + a.sin() * (r * 0.62),
        );
        let outer = Pos2::new(
            center.x + a.cos() * (r * 1.02),
            center.y + a.sin() * (r * 1.02),
        );
        painter.line_segment([inner, outer], Stroke::new(1.8_f32, color));
    }
}

pub fn paint_star_icon(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    filled: bool,
    color: Color32,
) {
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let a = -FRAC_PI_2 + (i as f32) * (PI / 5.0);
        let rad = if i % 2 == 0 { r } else { r * 0.44 };
        pts.push(Pos2::new(center.x + a.cos() * rad, center.y + a.sin() * rad));
    }
    if filled {
        for i in 0..10 {
            let p1 = pts[i];
            let p2 = pts[(i + 1) % 10];
            painter.add(egui::Shape::convex_polygon(
                vec![center, p1, p2],
                color,
                Stroke::NONE,
            ));
        }
    } else {
        pts.push(pts[0]);
        painter.add(egui::Shape::line(pts, Stroke::new(1.3_f32, color)));
    }
}

fn lighten(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        ((c.r() as f32) * factor).min(255.0) as u8,
        ((c.g() as f32) * factor).min(255.0) as u8,
        ((c.b() as f32) * factor).min(255.0) as u8,
        c.a(),
    )
}

fn darken(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        ((c.r() as f32) * factor) as u8,
        ((c.g() as f32) * factor) as u8,
        ((c.b() as f32) * factor) as u8,
        c.a(),
    )
}

pub fn paint_plus_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment(
        [
            Pos2::new(center.x - r, center.y),
            Pos2::new(center.x + r, center.y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x, center.y - r),
            Pos2::new(center.x, center.y + r),
        ],
        stroke,
    );
}

/// GPU-interpolated vertical gradient circle (gives anodized obsidian glass depth).
fn paint_vertical_gradient_disc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    top_color: Color32,
    bottom_color: Color32,
) {
    const SEGMENTS: usize = 48;
    let mut mesh = egui::Mesh::default();
    let mid_color = lerp_color(top_color, bottom_color, 0.52);
    mesh.colored_vertex(center, mid_color);

    for s in 0..SEGMENTS {
        let ang = (s as f32 / SEGMENTS as f32) * TAU;
        let dy = ang.sin(); // -1.0 at top, +1.0 at bottom
        let t = (dy * 0.5 + 0.5).clamp(0.0, 1.0);
        let col = lerp_color(top_color, bottom_color, t);
        mesh.colored_vertex(
            Pos2::new(center.x + ang.cos() * radius, center.y + dy * radius),
            col,
        );
    }
    for s in 0..SEGMENTS {
        let next = (s + 1) % SEGMENTS;
        mesh.add_triangle(0, 1 + s as u32, 1 + next as u32);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn eval_cubic(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    let u2 = u * u;
    let t2 = t * t;
    Pos2::new(
        u2 * u * p0.x + 3.0 * u2 * t * p1.x + 3.0 * u * t2 * p2.x + t2 * t * p3.x,
        u2 * u * p0.y + 3.0 * u2 * t * p1.y + 3.0 * u * t2 * p2.y + t2 * t * p3.y,
    )
}

/// Sculpted curved heraldic shield (smooth Bézier flanks, subtle vertical gradient fill).
fn paint_sculpted_shield(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    stroke_color: Color32,
    fill_top: Color32,
    fill_bottom: Color32,
) {
    let pt = |x: f32, y: f32| Pos2::new(center.x + x * radius, center.y + y * radius);

    let top = pt(0.0, -0.96);
    let r_shoulder = pt(0.80, -0.62);
    let bottom = pt(0.0, 0.98);
    let l_shoulder = pt(-0.80, -0.62);

    let mut outline: Vec<Pos2> = Vec::with_capacity(40);
    // Top-right gentle arch
    for i in 0..8 {
        let t = i as f32 / 8.0;
        outline.push(eval_cubic(
            top,
            pt(0.28, -0.92),
            pt(0.62, -0.78),
            r_shoulder,
            t,
        ));
    }
    // Right curved flank down to bottom apex
    for i in 0..12 {
        let t = i as f32 / 12.0;
        outline.push(eval_cubic(
            r_shoulder,
            pt(0.82, 0.08),
            pt(0.56, 0.66),
            bottom,
            t,
        ));
    }
    // Left curved flank back up to left shoulder
    for i in 0..12 {
        let t = i as f32 / 12.0;
        outline.push(eval_cubic(
            bottom,
            pt(-0.56, 0.66),
            pt(-0.82, 0.08),
            l_shoulder,
            t,
        ));
    }
    // Top-left gentle arch back to crest
    for i in 0..8 {
        let t = i as f32 / 8.0;
        outline.push(eval_cubic(
            l_shoulder,
            pt(-0.62, -0.78),
            pt(-0.28, -0.92),
            top,
            t,
        ));
    }

    // Smooth vertical gradient fill via GPU triangle fan
    let mut mesh = egui::Mesh::default();
    let mid_fill = lerp_color(fill_top, fill_bottom, 0.48);
    mesh.colored_vertex(center, mid_fill);
    for &p in &outline {
        let t = (((p.y - (center.y - radius)) / (2.0 * radius))).clamp(0.0, 1.0);
        mesh.colored_vertex(p, lerp_color(fill_top, fill_bottom, t));
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + ((i + 1) % n));
    }
    painter.add(egui::Shape::mesh(mesh));

    // Crisp vector stroke
    outline.push(outline[0]);
    painter.add(egui::Shape::line(outline, Stroke::new(1.7_f32, stroke_color)));
}

/// Interactive machined obsidian-glass medallion with precision instrument dial,
/// specular top rim, smooth radial aura, and sculpted curved Relay shield.
#[allow(clippy::too_many_arguments)]
pub fn paint_shield_emblem_animated(
    painter: &egui::Painter,
    center: Pos2,
    status_color: Color32,
    theme_accent: Color32,
    connected: bool,
    connecting: bool,
    hover_t: f32,
    press_t: f32,
    time: f64,
) {
    let pulse = ((time * 1.35).sin() as f32) * 0.5 + 0.5;
    let scale = 1.0 + 0.024 * hover_t - 0.042 * press_t;
    let dial_r = 46.0 * scale;
    let disc_r = 35.5 * scale;

    // 1. Soft GPU radial aura behind the medallion (never muddy red when disconnected)
    let (aura_col, aura_r, aura_alpha) = if connected {
        (
            theme_accent,
            78.0 * scale,
            60.0 + pulse * 14.0 + hover_t * 16.0,
        )
    } else if connecting {
        (status_color, 72.0 * scale, 50.0 + pulse * 14.0)
    } else {
        (
            lerp_color(Color32::from_rgb(96, 112, 152), theme_accent, hover_t * 0.72),
            64.0 * scale,
            18.0 + hover_t * 26.0,
        )
    };
    paint_smooth_radial_glow(painter, center, aura_r, aura_col, aura_alpha, 2.35);

    // 2. Outer precision instrument bezel & 24 micro dial ticks
    let track_col = if connected {
        with_alpha(theme_accent, (52.0 + hover_t * 28.0) as u8)
    } else if connecting {
        with_alpha(status_color, 44)
    } else {
        lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 16),
            with_alpha(theme_accent, 58),
            hover_t,
        )
    };
    painter.circle_stroke(center, dial_r, Stroke::new(1.0_f32, track_col));

    let tick_base_col = if connected {
        theme_accent
    } else if connecting {
        status_color
    } else {
        lerp_color(Color32::from_rgb(165, 176, 204), theme_accent, hover_t * 0.65)
    };
    for i in 0..24 {
        let ang = (i as f32 / 24.0) * TAU;
        let is_cardinal = i % 6 == 0;
        let tick_len = if is_cardinal { 3.6 } else { 2.0 } * scale;
        let a = if is_cardinal {
            if connected { 72 } else { 36 }
        } else if connected {
            34
        } else {
            18
        };
        let (sa, ca) = ang.sin_cos();
        let p0 = Pos2::new(center.x + ca * (dial_r - tick_len), center.y + sa * (dial_r - tick_len));
        let p1 = Pos2::new(center.x + ca * dial_r, center.y + sa * dial_r);
        painter.line_segment(
            [p0, p1],
            Stroke::new(if is_cardinal { 1.15_f32 } else { 0.85_f32 }, with_alpha(tick_base_col, a)),
        );
    }

    // 3. State ring animation on the dial track
    if connecting {
        // Tapered smooth comet spinner + glowing head
        let head_angle = (time as f32) * 3.6;
        let sweep = 2.35_f32;
        let segs = 32;
        for i in 0..segs {
            let t0 = i as f32 / segs as f32;
            let t1 = (i + 1) as f32 / segs as f32;
            let a0 = head_angle - sweep * (1.0 - t0);
            let a1 = head_angle - sweep * (1.0 - t1);
            let alpha = (t1.powf(1.8) * 235.0) as u8;
            if alpha >= 4 {
                painter.line_segment(
                    [
                        Pos2::new(center.x + a0.cos() * dial_r, center.y + a0.sin() * dial_r),
                        Pos2::new(center.x + a1.cos() * dial_r, center.y + a1.sin() * dial_r),
                    ],
                    Stroke::new(2.1_f32, with_alpha(status_color, alpha)),
                );
            }
        }
        let head = Pos2::new(
            center.x + head_angle.cos() * dial_r,
            center.y + head_angle.sin() * dial_r,
        );
        painter.circle_filled(head, 5.2, with_alpha(status_color, 55));
        painter.circle_filled(head, 2.3, lighten(status_color, 1.25));
    } else if connected {
        // Luminous steady accent ring + slowly orbiting specular sheen arc
        painter.circle_stroke(
            center,
            dial_r,
            Stroke::new(
                1.35_f32,
                with_alpha(theme_accent, (88.0 + pulse * 28.0 + hover_t * 24.0) as u8),
            ),
        );
        let orbit = (time as f32) * 0.55;
        let sweep = 1.25_f32;
        let segs = 20;
        for i in 0..segs {
            let t0 = i as f32 / segs as f32;
            let t1 = (i + 1) as f32 / segs as f32;
            let mid = (t0 + t1) * 0.5;
            let a0 = orbit + (t0 - 0.5) * sweep;
            let a1 = orbit + (t1 - 0.5) * sweep;
            let alpha = ((mid * PI).sin().powf(1.4) * 195.0) as u8;
            if alpha >= 6 {
                painter.line_segment(
                    [
                        Pos2::new(center.x + a0.cos() * dial_r, center.y + a0.sin() * dial_r),
                        Pos2::new(center.x + a1.cos() * dial_r, center.y + a1.sin() * dial_r),
                    ],
                    Stroke::new(1.8_f32, with_alpha(lighten(theme_accent, 1.32), alpha)),
                );
            }
        }
    } else if hover_t > 0.02 {
        // Subtle top-lit hover halo inviting click-to-connect
        let segs = 20;
        let start = -PI * 0.85;
        let end = -PI * 0.15;
        for i in 0..segs {
            let t0 = i as f32 / segs as f32;
            let t1 = (i + 1) as f32 / segs as f32;
            let mid = (t0 + t1) * 0.5;
            let a0 = start + (end - start) * t0;
            let a1 = start + (end - start) * t1;
            let alpha = ((mid * PI).sin() * hover_t * 145.0) as u8;
            if alpha >= 4 {
                painter.line_segment(
                    [
                        Pos2::new(center.x + a0.cos() * dial_r, center.y + a0.sin() * dial_r),
                        Pos2::new(center.x + a1.cos() * dial_r, center.y + a1.sin() * dial_r),
                    ],
                    Stroke::new(1.6_f32, with_alpha(theme_accent, alpha)),
                );
            }
        }
    }

    // 4. Floating drop shadow + machined anodized obsidian glass disc
    painter.circle_filled(
        Pos2::new(center.x, center.y + 3.2 * scale),
        disc_r + 1.5,
        Color32::from_rgba_unmultiplied(0, 0, 0, 96),
    );

    let disc_top = if connected {
        lerp_color(Color32::from_rgb(28, 33, 48), theme_accent, 0.20 + hover_t * 0.06)
    } else if connecting {
        lerp_color(Color32::from_rgb(28, 33, 48), status_color, 0.15)
    } else {
        lerp_color(Color32::from_rgb(28, 32, 46), theme_accent, hover_t * 0.13)
    };
    let disc_bottom = Color32::from_rgb(11, 13, 20);
    paint_vertical_gradient_disc(painter, center, disc_r, disc_top, disc_bottom);

    // Crisp outer disc rim
    let rim_col = if connected {
        with_alpha(theme_accent, (125.0 + hover_t * 45.0) as u8)
    } else if connecting {
        with_alpha(status_color, 115)
    } else {
        lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 24),
            with_alpha(theme_accent, 115),
            hover_t,
        )
    };
    painter.circle_stroke(center, disc_r, Stroke::new(1.1_f32, rim_col));

    // Specular overhead glass catchlight along the upper rim (-148° to -32°)
    let spec_segs = 18;
    let spec_start = -PI * 0.82;
    let spec_end = -PI * 0.18;
    let spec_r = disc_r - 0.85;
    for i in 0..spec_segs {
        let t0 = i as f32 / spec_segs as f32;
        let t1 = (i + 1) as f32 / spec_segs as f32;
        let mid = (t0 + t1) * 0.5;
        let a0 = spec_start + (spec_end - spec_start) * t0;
        let a1 = spec_start + (spec_end - spec_start) * t1;
        let alpha = ((mid * PI).sin() * (56.0 + hover_t * 28.0)) as u8;
        if alpha >= 4 {
            painter.line_segment(
                [
                    Pos2::new(center.x + a0.cos() * spec_r, center.y + a0.sin() * spec_r),
                    Pos2::new(center.x + a1.cos() * spec_r, center.y + a1.sin() * spec_r),
                ],
                Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(255, 255, 255, alpha)),
            );
        }
    }

    // 5. Sculpted curved Relay shield + crisp state-aware center glyph
    let shield_r = 15.2 * scale;
    let (shield_stroke, fill_top, fill_bot) = if connected {
        (
            lighten(theme_accent, 1.18),
            with_alpha(theme_accent, 84),
            with_alpha(theme_accent, 22),
        )
    } else if connecting {
        (
            status_color,
            with_alpha(status_color, 64),
            with_alpha(status_color, 18),
        )
    } else {
        (
            lerp_color(
                Color32::from_rgb(198, 206, 224),
                lighten(theme_accent, 1.15),
                hover_t,
            ),
            lerp_color(
                Color32::from_rgba_unmultiplied(210, 220, 240, 26),
                with_alpha(theme_accent, 48),
                hover_t,
            ),
            Color32::from_rgba_unmultiplied(180, 192, 220, 6),
        )
    };
    paint_sculpted_shield(painter, center, shield_r, shield_stroke, fill_top, fill_bot);

    if connected {
        // Razor-sharp checkmark inside the illuminated shield
        let s = scale;
        let p0 = Pos2::new(center.x - 4.4 * s, center.y + 0.3 * s);
        let p1 = Pos2::new(center.x - 1.0 * s, center.y + 3.6 * s);
        let p2 = Pos2::new(center.x + 5.0 * s, center.y - 3.2 * s);
        let chk = Stroke::new(2.0_f32, Color32::WHITE);
        painter.line_segment([p0, p1], chk);
        painter.line_segment([p1, p2], chk);
    } else if connecting {
        // Three gentle sequential pulse dots
        for idx in 0..3 {
            let phase = ((time * 4.5 - idx as f64 * 0.7).sin() as f32) * 0.5 + 0.5;
            let dx = (idx as f32 - 1.0) * 4.4 * scale;
            let a = (95.0 + phase * 160.0) as u8;
            painter.circle_filled(
                Pos2::new(center.x + dx, center.y + 0.4 * scale),
                1.35 * scale,
                with_alpha(Color32::WHITE, a),
            );
        }
    } else {
        // Clean geometric power symbol inside the shield (subtle click-to-connect cue)
        let pr = 4.4 * scale;
        let p_col = lerp_color(
            Color32::from_rgb(206, 214, 232),
            Color32::WHITE,
            hover_t,
        );
        let arc_segs = 14;
        let a_start = -FRAC_PI_2 + 0.58;
        let a_end = -FRAC_PI_2 + TAU - 0.58;
        let mut pts = Vec::with_capacity(arc_segs + 1);
        for i in 0..=arc_segs {
            let a = a_start + (a_end - a_start) * (i as f32 / arc_segs as f32);
            pts.push(Pos2::new(
                center.x + a.cos() * pr,
                center.y + 0.8 * scale + a.sin() * pr,
            ));
        }
        painter.add(egui::Shape::line(pts, Stroke::new(1.45_f32, p_col)));
        painter.line_segment(
            [
                Pos2::new(center.x, center.y + 0.8 * scale - pr - 1.2 * scale),
                Pos2::new(center.x, center.y + 0.8 * scale - 0.6 * scale),
            ],
            Stroke::new(1.55_f32, p_col),
        );
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_rate(bps: f64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bps >= MB {
        format!("{:.1} MB/s", bps / MB)
    } else if bps >= KB {
        format!("{:.0} KB/s", bps / KB)
    } else {
        format!("{:.0} B/s", bps)
    }
}

pub fn format_uptime(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}
