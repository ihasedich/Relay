use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use relay_core::{
    AccentTheme, BackgroundEffects, BackgroundStyle, EffectLevel, FlatFill, Provider, SurfaceTheme,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

mod map;

// Obsidian / Carbon Black-ish Palette (crisp contrast on deep obsidian)
pub const BG_BASE: Color32 = Color32::from_rgb(10, 11, 14); // #0A0B0E
pub const BG_CARD: Color32 = Color32::from_rgb(17, 19, 26); // #11131A
pub const BG_CARD_ALT: Color32 = Color32::from_rgb(23, 26, 35); // #171A23
pub const BG_HOVER: Color32 = Color32::from_rgb(30, 34, 46); // #1E222E
pub const BG_INPUT: Color32 = Color32::from_rgb(12, 14, 19); // #0C0E13

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(41, 46, 60);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(66, 75, 96);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(242, 244, 248); // #F2F4F8
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(177, 186, 206);
pub const TEXT_DIM: Color32 = Color32::from_rgb(139, 149, 172);
pub const MOTION_TIME: f32 = 0.16;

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
pub const PROTON_FG: Color32 = Color32::from_rgb(171, 148, 255);
pub const PROTON_BG: Color32 = Color32::from_rgb(30, 22, 54); // #1E1636

pub fn accent_color_with_custom(theme: AccentTheme, custom_rgb: [u8; 3]) -> Color32 {
    match theme {
        AccentTheme::Emerald => Color32::from_rgb(44, 200, 115),
        AccentTheme::OceanBlue => Color32::from_rgb(68, 156, 248),
        AccentTheme::Cyan => Color32::from_rgb(34, 211, 238),
        AccentTheme::Violet => Color32::from_rgb(156, 118, 245),
        AccentTheme::Rose => Color32::from_rgb(244, 93, 142),
        AccentTheme::Crimson => Color32::from_rgb(232, 93, 104),
        AccentTheme::Amber => Color32::from_rgb(245, 158, 11),
        AccentTheme::MullvadGold => Color32::from_rgb(232, 184, 78),
        AccentTheme::Mono => Color32::from_rgb(226, 232, 240),
        AccentTheme::Custom => Color32::from_rgb(custom_rgb[0], custom_rgb[1], custom_rgb[2]),
    }
}

pub fn logo_icon(settings: &relay_core::AppSettings) -> std::sync::Arc<egui::IconData> {
    static SOURCE: std::sync::LazyLock<egui::IconData> = std::sync::LazyLock::new(|| {
        eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/relay.png"))
            .expect("invalid embedded Relay icon")
    });

    // Map the violet artwork's shadows, glass and highlights onto the accent.
    // The white lock and transparent antialiased edges must survive recoloring.
    let accent = accent_color_with_custom(settings.accent_theme, settings.custom_accent_rgb);
    let glass = lerp_color(BG_BASE, accent, 0.78);
    let palette: [Color32; 256] = std::array::from_fn(|level| {
        let t = level as f32;
        if t < 180.0 {
            lerp_color(BG_BASE, glass, (t / 180.0).powf(1.6))
        } else {
            lerp_color(glass, Color32::WHITE, (t - 180.0) / 75.0)
        }
    });
    let mut icon = SOURCE.clone();
    for pixel in icon.rgba.as_chunks_mut::<4>().0 {
        // Green and blue are the darkest and lightest channels in the source.
        let level = usize::midpoint(pixel[1] as usize, pixel[2] as usize);
        pixel[..3].copy_from_slice(&palette[level].to_array()[..3]);
    }
    std::sync::Arc::new(icon)
}

pub fn surface_base_color(theme: SurfaceTheme, custom_rgb: [u8; 3]) -> Color32 {
    match theme {
        SurfaceTheme::Obsidian => BG_BASE,
        SurfaceTheme::Pitch => Color32::from_rgb(4, 4, 6),
        SurfaceTheme::Midnight => Color32::from_rgb(9, 14, 27),
        SurfaceTheme::Graphite => Color32::from_rgb(17, 18, 22),
        SurfaceTheme::Nord => Color32::from_rgb(18, 23, 33),
        SurfaceTheme::Custom => Color32::from_rgb(custom_rgb[0], custom_rgb[1], custom_rgb[2]),
    }
}

pub fn flat_surface(base: Color32, accent: Color32, fill: FlatFill) -> Color32 {
    match fill {
        FlatFill::Surface => base,
        FlatFill::Black => Color32::BLACK,
        FlatFill::Tinted => lerp_color(base, accent, 0.12),
    }
}

/// Picks crisp dark or light foreground text automatically for any preset or custom accent color.
pub fn contrast_text_on(bg: Color32) -> Color32 {
    let luma = 0.299 * (bg.r() as f32) + 0.587 * (bg.g() as f32) + 0.114 * (bg.b() as f32);
    if luma >= 140.0 {
        Color32::from_rgb(8, 12, 14)
    } else {
        Color32::from_rgb(248, 250, 252)
    }
}

pub fn format_hex_rgb(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

pub fn parse_hex_rgb(input: &str) -> Option<[u8; 3]> {
    let s = input.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h as u32) / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

pub fn rgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta < 1e-5 {
        0.0
    } else if (max - r).abs() < 1e-5 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-5 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let s = if max < 1e-5 { 0.0 } else { delta / max };
    (h, s, max)
}

pub fn provider_colors(provider: Provider) -> (Color32, Color32) {
    match provider {
        Provider::Mullvad => (MULLVAD_FG, MULLVAD_BG),
        Provider::Pia => (PIA_FG, PIA_BG),
        Provider::Proton => (PROTON_FG, PROTON_BG),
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

/// Smoothly interpolates a `Color32` toward `target` across frames using frame-rate-independent
/// exponential smoothing, automatically requesting repaints until settled.
pub fn smooth_color(
    ctx: &egui::Context,
    id: egui::Id,
    target: Color32,
    duration: f32,
) -> Color32 {
    let target_f = [
        target.r() as f32,
        target.g() as f32,
        target.b() as f32,
        target.a() as f32,
    ];
    let prev: Option<[f32; 4]> = ctx.data(|d| d.get_temp(id));
    let cur = match prev {
        None => target_f,
        Some(mut cur) => {
            let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.05);
            let alpha = 1.0 - (-dt * (4.5 / duration.max(0.05))).exp();
            let mut max_diff = 0.0_f32;
            for i in 0..4 {
                cur[i] += (target_f[i] - cur[i]) * alpha;
                max_diff = max_diff.max((target_f[i] - cur[i]).abs());
            }
            if max_diff > 0.6 {
                ctx.request_repaint();
                cur
            } else {
                target_f
            }
        }
    };
    ctx.data_mut(|d| d.insert_temp(id, cur));
    Color32::from_rgba_unmultiplied(
        cur[0].round().clamp(0.0, 255.0) as u8,
        cur[1].round().clamp(0.0, 255.0) as u8,
        cur[2].round().clamp(0.0, 255.0) as u8,
        cur[3].round().clamp(0.0, 255.0) as u8,
    )
}

pub fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(1.0),
            CornerRadius::same(9),
            Stroke::new(1.5_f32, TEXT_PRIMARY),
            StrokeKind::Inside,
        );
    }
}

pub fn reveal_progress(ctx: &egui::Context, id: egui::Id, open: bool, duration: f32) -> f32 {
    let duration = if ctx.style().animation_time == 0.0 { 0.0 } else { duration };
    let t = ctx.animate_bool_with_time(id, open, duration);
    // Smoothstep is symmetric on reversal and avoids a sudden burst of travel at mid-frame.
    t * t * (3.0 - 2.0 * t)
}

pub fn animated_reveal(
    ui: &mut Ui,
    id: egui::Id,
    open: bool,
    duration: f32,
    add_contents: impl FnOnce(&mut Ui),
) -> f32 {
    let progress = reveal_progress(ui.ctx(), id, open, duration);
    reveal_body(ui, id, progress, add_contents);
    progress
}

/// Keep the same child, layout constraints and widget IDs from first frame to last.
/// Only the clip and the space reserved in the parent change during the transition.
pub fn reveal_body(ui: &mut Ui, id: egui::Id, progress: f32, add_contents: impl FnOnce(&mut Ui)) {
    if progress == 0.0 {
        ui.skip_ahead_auto_ids(1);
        return;
    }

    let height_id = id.with("natural_height");
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id));
    if progress < 1.0 {
        let last_height = ui.ctx().data(|d| d.get_temp::<f32>(height_id)).unwrap_or_default();
        let mut clip = ui.clip_rect();
        clip.max.y = clip.max.y.min(child.max_rect().top() + last_height * progress);
        child.set_clip_rect(clip);
        child.multiply_opacity((progress * 2.0).min(1.0));
    }
    add_contents(&mut child);
    let height = child.min_size().y;
    ui.ctx().data_mut(|d| d.insert_temp(height_id, height));
    ui.add_space((height + ui.spacing().item_spacing.y) * progress);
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

/// Renders a single-row horizontal strip of exact height `height` where left-aligned labels,
/// badges, toggles, and right-aligned buttons all share the exact same vertical midpoint.
/// Avoids egui's default `ui.horizontal` quirk where early labels center inside 18px before a
/// taller right-hand button expands the row downward.
pub fn aligned_row<R>(
    ui: &mut Ui,
    width: f32,
    height: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_height(height);
            ui.set_width(width);
            ui.spacing_mut().interact_size.y = height;
            add_contents(ui)
        },
    )
    .inner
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
    style.animation_time = MOTION_TIME;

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
    let bg_hit = ui.interact(hit_rect, id.with("hit_bg"), Sense::click() - Sense::focusable_noninteractive());
    if bg_hit.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }

    // Use `new_child` (not `allocate_new_ui`) so the inset `text_rect` NEVER rewinds
    // or overwrites the parent `ui`'s layout cursor after `outer_rect` was allocated.
    let mut child_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id.with("inner"))
            .max_rect(text_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let mut edit = egui::TextEdit::singleline(value)
        .id(id)
        .hint_text(egui::RichText::new(hint).color(TEXT_DIM))
        .font(font)
        .margin(egui::Margin::ZERO)
        .vertical_align(Align::Center)
        .frame(false)
        .desired_width(text_rect.width());
    if password {
        edit = edit.password(true);
    }
    let resp = child_ui.add_sized(text_rect.size(), edit);
    if resp.has_focus() {
        ui.painter().rect_stroke(
            outer_rect,
            CornerRadius::same(8),
            Stroke::new(1.5_f32, TEXT_SECONDARY),
            StrokeKind::Inside,
        );
    }
    let enter = resp.lost_focus() && child_ui.input(|i| i.key_pressed(egui::Key::Enter));

    (resp, enter)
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

    focus_ring(ui, &resp);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Compact dark secondary button with ease-out hover & tactile press feedback.
pub fn subtle_button(ui: &mut Ui, label: &str, width: Option<f32>) -> Response {
    let w = width.unwrap_or_else(|| ui.available_width());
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
    focus_ring(ui, &resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn provider_button(ui: &mut Ui, provider: Provider) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::click());
    let (color, tint) = provider_colors(provider);
    let hover = ui.ctx().animate_bool(resp.id, resp.hovered() || resp.has_focus());
    let pressed = resp.is_pointer_button_down_on();
    let fill = if pressed { tint } else { lerp_color(BG_CARD, BG_HOVER, hover) };
    let border = lerp_color(BORDER_STRONG, color, hover);
    ui.painter().rect(
        rect,
        CornerRadius::same(12),
        fill,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let badge = Rect::from_center_size(
        rect.left_center() + Vec2::new(34.0, 0.0),
        Vec2::new(38.0, 26.0),
    );
    paint_provider_badge_at(ui.painter(), badge, provider, color, tint);
    ui.painter().text(
        rect.left_center() + Vec2::new(66.0, 0.0),
        Align2::LEFT_CENTER,
        provider.full_name(),
        FontId::proportional(14.5),
        TEXT_PRIMARY,
    );
    paint_arrow_right(
        ui.painter(),
        rect.right_center() - Vec2::new(24.0, 0.0),
        5.5,
        lerp_color(TEXT_SECONDARY, color, hover),
    );
    focus_ring(ui, &resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Compact pill badge identifying a VPN provider (`MV`, `PIA`, or `PR`).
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
        let how_on = reveal_progress(ui.ctx(), resp.id, *on, MOTION_TIME);
        let hover_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let down = resp.is_pointer_button_down_on();
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.12 },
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
    focus_ring(ui, &resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Compact pill toggle chip (`height = 26px`, `CornerRadius::same(8)`) with subtle active
/// accent fill/border and tactile hover/press spring.
pub fn toggle_chip(ui: &mut Ui, label: &str, on: &mut bool, accent: Color32) -> Response {
    let font = FontId::new(11.5, FontFamily::Proportional);
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), TEXT_PRIMARY)
        .size()
        .x;
    let desired = Vec2::new((text_w + 22.0).max(48.0), 26.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let on_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("on"), *on, 0.14),
        );
        let hover_t = ease_out_quint(
            ui.ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12),
        );
        let down = resp.is_pointer_button_down_on();
        let press_t = ease_out_quint(ui.ctx().animate_bool_with_time(
            resp.id.with("p"),
            down,
            if down { 0.06 } else { 0.14 },
        ));

        let off_bg = lerp_color(BG_CARD_ALT, BG_HOVER, hover_t);
        let on_bg = lerp_color(
            lerp_color(BG_CARD, accent, 0.18),
            lerp_color(BG_CARD, accent, 0.26),
            hover_t,
        );
        let bg = lerp_color(off_bg, on_bg, on_t);

        let off_border = lerp_color(BORDER_SUBTLE, BORDER_STRONG, hover_t);
        let on_border = with_alpha(accent, (120.0 + hover_t * 50.0) as u8);
        let border = lerp_color(off_border, on_border, on_t);

        let off_fg = lerp_color(TEXT_SECONDARY, TEXT_PRIMARY, hover_t);
        let on_fg = lerp_color(TEXT_PRIMARY, lighten(accent, 1.25), 0.35);
        let fg = lerp_color(off_fg, on_fg, on_t);

        let draw_rect =
            Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.03 * press_t));
        ui.painter().rect(
            draw_rect,
            CornerRadius::same(8),
            bg,
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        ui.painter()
            .text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Paint the selected segment above every hover fill, then paint all labels on top.
pub fn segmented_tabs(
    ui: &mut Ui,
    labels: &[&str],
    active: usize,
    accent: Color32,
) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }
    let (outer, bar) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
    let inner = outer.shrink(3.0);
    let width = inner.width() / labels.len() as f32;
    let slot = |index: f32| {
        Rect::from_min_size(
            inner.min + Vec2::new(index * width, 0.0),
            Vec2::new(width, inner.height()),
        )
    };
    ui.painter().rect(
        outer,
        CornerRadius::same(9),
        BG_INPUT,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let mut selected = active.min(labels.len() - 1);
    let mut focused = None;
    let mut hovered = None;
    for i in 0..labels.len() {
        let rect = slot(i as f32);
        let response = ui
            .interact(rect, bar.id.with(i), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            selected = i;
        }
        if response.hovered() {
            hovered = Some(i);
        }
        let fill = if response.is_pointer_button_down_on() { BG_HOVER } else { BG_CARD_ALT };
        let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.10);
        if hover > 0.0 {
            ui.painter().rect_filled(
                rect.shrink(1.0),
                CornerRadius::same(7),
                with_alpha(fill, (hover * 220.0) as u8),
            );
        }
        if response.has_focus() {
            focused = Some(response);
        }
    }

    let duration = if focused.is_some() { 0.0 } else { ui.style().animation_time };
    let slide = ui.ctx().animate_value_with_time(bar.id.with("slide"), selected as f32, duration);
    let position = if duration == 0.0 { selected as f32 } else { slide };
    ui.painter().rect(
        slot(position).shrink(1.0),
        CornerRadius::same(7),
        lerp_color(BG_CARD_ALT, accent, 0.16),
        Stroke::new(1.0_f32, with_alpha(accent, 108)),
        StrokeKind::Inside,
    );
    for (i, &label) in labels.iter().enumerate() {
        let highlighted = i == selected || hovered == Some(i);
        ui.painter().text(
            slot(i as f32).center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.5),
            if highlighted { TEXT_PRIMARY } else { TEXT_SECONDARY },
        );
    }
    if let Some(response) = focused {
        focus_ring(ui, &response);
    }
    (selected != active).then_some(selected)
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

#[derive(Clone, Copy)]
pub struct Background {
    pub effects: BackgroundEffects,
    pub accent: Color32,
    pub surface: Color32,
    pub connected: bool,
    pub relay_coords: Option<(f64, f64)>,
    pub zoom: f32,
}

impl Background {
    /// `scale` is the number of preview points per dashboard point.
    pub fn paint(
        self,
        painter: &egui::Painter,
        rect: Rect,
        center: Pos2,
        style: BackgroundStyle,
        scale: f32,
    ) {
        let p = &painter.with_clip_rect(rect);
        match style {
            BackgroundStyle::PureObsidian => return,
            BackgroundStyle::AmbientMesh => paint_ambient_mesh(p, rect, center, self),
            BackgroundStyle::TopoGrid => paint_topo_grid(p, rect, center, self, scale),
            BackgroundStyle::WorldMap => {
                map::paint(p, rect, center, self.relay_coords, self.zoom, self.accent);
                if self.relay_coords.is_none() {
                    return;
                }
            }
        }
        let edge = if style == BackgroundStyle::WorldMap {
            (rect.height() * 0.24).min(180.0 * scale)
        } else {
            (rect.height() * 0.125).min(72.0 * scale)
        };
        paint_background_fade(p, rect, edge, self.surface);
    }
}

// Fade the artwork into the same surface used under the navigation and controls.
fn paint_background_fade(painter: &egui::Painter, rect: Rect, edge: f32, surface: Color32) {
    const STEPS: u32 = 8;
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve((4 * (STEPS + 1)) as usize);
    mesh.indices.reserve((12 * STEPS) as usize);
    for (start, delta) in [(rect.top(), edge), (rect.bottom(), -edge)] {
        for step in 0..=STEPS {
            let t = step as f32 / STEPS as f32;
            let y = start + delta * t;
            let color = surface.gamma_multiply(1.0 - t * t * (3.0 - 2.0 * t));
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(Pos2::new(rect.left(), y), color);
            mesh.colored_vertex(Pos2::new(rect.right(), y), color);
            if step > 0 {
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i, i - 1, i + 1);
            }
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_ambient_mesh(painter: &egui::Painter, rect: Rect, shield_center: Pos2, bg: Background) {
    let Background { accent, connected, effects, .. } = bg;
    let strength = match effects.glow_strength {
        EffectLevel::Low => 0.45,
        EffectLevel::Normal => 1.0,
        EffectLevel::High => 1.85,
    };
    let spread = match effects.glow_spread {
        EffectLevel::Low => 0.36,
        EffectLevel::Normal => 0.52,
        EffectLevel::High => 0.76,
    };
    let glow = if connected {
        accent
    } else {
        Color32::from_rgb(76, 98, 156)
    };

    let primary_r = rect.width().max(rect.height()) * spread;
    paint_smooth_radial_glow(
        painter,
        shield_center,
        primary_r,
        glow,
        strength * if connected { 58.0 } else { 32.0 },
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
        strength * 26.0,
        2.1,
    );
}

fn paint_topo_grid(
    painter: &egui::Painter,
    rect: Rect,
    shield_center: Pos2,
    bg: Background,
    scale: f32,
) {
    let Background { accent, connected, effects, .. } = bg;
    let spacing = match effects.radar_spacing {
        EffectLevel::Low => 0.78,
        EffectLevel::Normal => 1.0,
        EffectLevel::High => 1.32,
    } * scale;
    let tint = if connected {
        accent
    } else {
        Color32::from_rgb(92, 112, 158)
    };

    // 1. Silky vertex-interpolated glow dead-centered on the shield (zero concentric banding!)
    let glow_r = rect.width().min(rect.height()).clamp(220.0 * scale, 380.0 * scale) * 0.72;
    paint_smooth_radial_glow(
        painter,
        shield_center,
        glow_r,
        tint,
        if connected { 52.0 } else { 24.0 },
        2.4,
    );

    if effects.radar_dots {
        let step = (24.0 * spacing).max(3.0);
        let dot_color = Color32::from_rgb(92, 106, 140);
        let near_color = if connected { lerp_color(dot_color, tint, 0.35) } else { dot_color };
        paint_radar_dots(painter, rect, shield_center, step, scale, dot_color, near_color);
    }

    // Keep fine strokes legible even when the whole scene is reduced to a swatch.
    let line_width = scale.max(0.7);
    for (radius, alpha) in [(74.0, 28), (134.0, 19), (206.0, 12), (290.0, 7)] {
        let a = if connected { alpha } else { (alpha as f32 * 0.72) as u8 };
        painter.circle_stroke(shield_center, radius * spacing, Stroke::new(line_width, with_alpha(tint, a)));
    }

    let tick_r = 134.0 * spacing;
    let half_tick = (3.0 * scale).max(1.0);
    let stroke = Stroke::new(line_width, with_alpha(tint, if connected { 52 } else { 32 }));
    for dir in [Vec2::RIGHT, Vec2::LEFT, Vec2::UP, Vec2::DOWN] {
        let pos = shield_center + dir * tick_r;
        painter.line_segment([pos - dir * half_tick, pos + dir * half_tick], stroke);
    }
}

fn paint_radar_dots(
    painter: &egui::Painter,
    rect: Rect,
    shield_center: Pos2,
    step: f32,
    scale: f32,
    dot_color: Color32,
    near_color: Color32,
) {
    let max_fade_r = rect.width().max(rect.height()) * 0.58;
    let first_col = ((rect.left() - shield_center.x) / step).floor() as i32;
    let last_col = ((rect.right() - shield_center.x) / step).ceil() as i32;
    let first_row = ((rect.top() - shield_center.y) / step).floor() as i32;
    let last_row = ((rect.bottom() - shield_center.y) / step).ceil() as i32;

    for row in first_row..=last_row {
        let y = shield_center.y + row as f32 * step;
        if y < rect.top() + 4.0 * scale || y > rect.bottom() - 4.0 * scale {
            continue;
        }
        for col in first_col..=last_col {
            let x = shield_center.x + col as f32 * step;
            if x < rect.left() + 4.0 * scale || x > rect.right() - 4.0 * scale {
                continue;
            }
            let dist = (x - shield_center.x).hypot(y - shield_center.y);
            if dist < 54.0 * scale || dist >= max_fade_r {
                continue;
            }
            let edge_fade = 1.0 - (dist / max_fade_r).powf(1.6);
            let inner_fade = ((dist / scale - 54.0) / 36.0).min(1.0);
            let alpha = (edge_fade * inner_fade * 34.0) as u8;
            if alpha >= 4 {
                let color = if dist < 190.0 * scale { near_color } else { dot_color };
                painter.circle_filled(Pos2::new(x, y), scale.max(0.35), with_alpha(color, alpha));
            }
        }
    }
}

// ============================================================================
// Crisp Custom Vector Icons (zero Unicode tofu fallback risk)
// ============================================================================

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

pub fn paint_check_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let p1 = Pos2::new(center.x - r * 0.85, center.y + r * 0.05);
    let p2 = Pos2::new(center.x - r * 0.18, center.y + r * 0.72);
    let p3 = Pos2::new(center.x + r * 0.92, center.y - r * 0.62);
    let stroke = Stroke::new(1.65_f32, color);
    painter.line_segment([p1, p2], stroke);
    painter.line_segment([p2, p3], stroke);
}

/// Maps server RTT (milliseconds) to a crisp semantic latency color.
pub fn ping_color(ms: u32) -> Color32 {
    if ms <= 45 {
        ACCENT_SECURED
    } else if ms <= 115 {
        ACCENT_CONNECTING
    } else {
        ACCENT_UNSECURED
    }
}

/// Paints a crisp filled vector lightning bolt icon centered at `center`.
pub fn paint_bolt_icon(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    // Upper half triangle + lower half triangle for a sharp convex-safe bolt
    let top_tri = vec![
        Pos2::new(center.x + r * 0.18, center.y - r * 1.0),
        Pos2::new(center.x - r * 0.68, center.y + r * 0.10),
        Pos2::new(center.x + r * 0.10, center.y + r * 0.10),
    ];
    let bot_tri = vec![
        Pos2::new(center.x - r * 0.10, center.y - r * 0.10),
        Pos2::new(center.x + r * 0.68, center.y - r * 0.10),
        Pos2::new(center.x - r * 0.18, center.y + r * 1.0),
    ];
    painter.add(egui::Shape::convex_polygon(top_tri, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(bot_tri, color, Stroke::NONE));
}

/// Paints a compact 3-bar signal strength icon representing latency quality.
pub fn paint_signal_bars(painter: &egui::Painter, left_x: f32, center_y: f32, ms: u32) {
    let lit_bars = if ms <= 45 {
        3
    } else if ms <= 115 {
        2
    } else {
        1
    };
    let col = ping_color(ms);
    let dim = with_alpha(TEXT_DIM, 85);
    let bar_w = 2.0;
    let gap = 1.6;
    let heights = [4.0_f32, 6.8, 9.6];
    let bottom_y = center_y + 4.8;
    for (i, h) in heights.iter().enumerate() {
        let x = left_x + i as f32 * (bar_w + gap);
        let rect = Rect::from_min_max(Pos2::new(x, bottom_y - h), Pos2::new(x + bar_w, bottom_y));
        painter.rect_filled(
            rect,
            CornerRadius::same(1),
            if i < lit_bars { col } else { dim },
        );
    }
}

/// Paints right-aligned `[3-bar icon] 18 ms` ending at `right_x` and returns the left edge `x`.
pub fn paint_ping_badge(painter: &egui::Painter, right_x: f32, center_y: f32, ms: u32) -> f32 {
    let label = format!("{ms} ms");
    let font = FontId::new(10.8, FontFamily::Proportional);
    let col = ping_color(ms);
    let galley = painter.layout_no_wrap(label, font, col);
    let text_x = right_x - galley.size().x;
    painter.galley(
        Pos2::new(text_x, center_y - galley.size().y * 0.5),
        galley,
        col,
    );
    let bars_w = 9.2;
    let bars_x = text_x - bars_w - 4.0;
    paint_signal_bars(painter, bars_x, center_y, ms);
    bars_x
}

/// GPU-interpolated vertical gradient circle (gives anodized obsidian surface depth).
fn paint_vertical_gradient_disc(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    top_color: Color32,
    bottom_color: Color32,
) {
    const SEGMENTS: usize = 56;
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

/// Focal button scaled to the current dashboard layout:
/// 1. Smooth GPU radial aura
/// 2. Crisp dark obsidian disc (`r = 36px`) + clean outer state ring (`r = 43px`)
/// 3. Single bold centered glyph (power icon / 3-dot pulse / closed lock)
#[allow(clippy::too_many_arguments)]
pub fn paint_shield_emblem_animated(
    painter: &egui::Painter,
    rect: Rect,
    status_color: Color32,
    theme_accent: Color32,
    connected: bool,
    connecting: bool,
    hover_t: f32,
    press_t: f32,
    time: f64,
) {
    let pulse = ((time * 1.35).sin() as f32) * 0.5 + 0.5;
    let center = rect.center();
    let scale = rect.width() / 96.0 * (1.0 + 0.024 * hover_t - 0.042 * press_t);
    let disc_r = 36.0 * scale;
    let halo_r = 43.0 * scale;

    // Layer 1: Smooth GPU radial aura
    let (aura_col, aura_r, aura_alpha) = if connected {
        (
            theme_accent,
            76.0 * scale,
            64.0 + pulse * 14.0 + hover_t * 16.0,
        )
    } else if connecting {
        (status_color, 70.0 * scale, 48.0 + pulse * 14.0)
    } else {
        (
            lerp_color(Color32::from_rgb(92, 108, 148), theme_accent, hover_t * 0.78),
            62.0 * scale,
            16.0 + hover_t * 28.0,
        )
    };
    paint_smooth_radial_glow(painter, center, aura_r, aura_col, aura_alpha, 2.35);

    // Layer 2a: Outer state halo ring (r = 43px * scale)
    if connecting {
        painter.circle_stroke(
            center,
            halo_r,
            Stroke::new(1.0_f32, with_alpha(status_color, 28)),
        );
        let head_angle = (time as f32) * 3.5;
        let sweep = 2.25_f32;
        let segs = 36;
        for i in 0..segs {
            let t0 = i as f32 / segs as f32;
            let t1 = (i + 1) as f32 / segs as f32;
            let a0 = head_angle - sweep * (1.0 - t0);
            let a1 = head_angle - sweep * (1.0 - t1);
            let alpha = (t1.powf(1.85) * 235.0) as u8;
            if alpha >= 4 {
                painter.line_segment(
                    [
                        Pos2::new(center.x + a0.cos() * halo_r, center.y + a0.sin() * halo_r),
                        Pos2::new(center.x + a1.cos() * halo_r, center.y + a1.sin() * halo_r),
                    ],
                    Stroke::new(2.0_f32, with_alpha(status_color, alpha)),
                );
            }
        }
        let head = Pos2::new(
            center.x + head_angle.cos() * halo_r,
            center.y + head_angle.sin() * halo_r,
        );
        painter.circle_filled(head, 4.6 * scale, with_alpha(status_color, 52));
        painter.circle_filled(head, 2.1 * scale, lighten(status_color, 1.25));
    } else if connected {
        let halo_alpha = (74.0 + pulse * 36.0 + hover_t * 24.0) as u8;
        painter.circle_stroke(
            center,
            halo_r,
            Stroke::new(1.2_f32, with_alpha(theme_accent, halo_alpha)),
        );
    } else {
        let ring_col = lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
            with_alpha(theme_accent, 84),
            hover_t,
        );
        painter.circle_stroke(center, halo_r, Stroke::new(1.0_f32, ring_col));
    }

    // Layer 2b: Floating drop shadow + single crisp dark obsidian disc (#1A1E2A -> #10131B)
    painter.circle_filled(
        Pos2::new(center.x, center.y + 2.6 * scale),
        disc_r + 1.0,
        Color32::from_rgba_unmultiplied(0, 0, 0, 86),
    );

    let base_top = Color32::from_rgb(26, 30, 42); // #1A1E2A
    let base_bot = Color32::from_rgb(16, 19, 27); // #10131B
    let (disc_top, disc_bot) = if connected {
        (
            lerp_color(base_top, theme_accent, 0.24 + hover_t * 0.07),
            lerp_color(base_bot, theme_accent, 0.10),
        )
    } else if connecting {
        (
            lerp_color(base_top, status_color, 0.14),
            lerp_color(base_bot, status_color, 0.04),
        )
    } else {
        (
            lerp_color(base_top, theme_accent, hover_t * 0.12),
            base_bot,
        )
    };
    paint_vertical_gradient_disc(painter, center, disc_r, disc_top, disc_bot);

    // Subtle illuminated inner core when connected
    if connected {
        paint_smooth_radial_glow(
            painter,
            center,
            disc_r * 0.80,
            theme_accent,
            52.0 + pulse * 16.0,
            1.85,
        );
    }

    // Crisp anti-aliased 1.25px border ring
    let rim_col = if connected {
        with_alpha(theme_accent, (152.0 + hover_t * 46.0) as u8)
    } else if connecting {
        with_alpha(status_color, 132)
    } else {
        lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            with_alpha(theme_accent, 145),
            hover_t,
        )
    };
    painter.circle_stroke(center, disc_r, Stroke::new(1.25_f32, rim_col));

    // Layer 3: ONE bold, razor-crisp centered icon (zero icon-inside-icon)
    if connected {
        let stroke = Stroke::new(2.2 * scale, Color32::WHITE);
        let body = Rect::from_center_size(
            center + Vec2::new(0.0, 4.0) * scale,
            Vec2::new(20.0, 15.0) * scale,
        );
        let mut shackle = Vec::with_capacity(19);
        shackle.push(body.center_top() - Vec2::new(6.2 * scale, 0.0));
        for i in 0..=16 {
            let angle = PI + PI * i as f32 / 16.0;
            shackle.push(center + Vec2::new(6.2 * angle.cos(), -6.0 + 6.2 * angle.sin()) * scale);
        }
        shackle.push(body.center_top() + Vec2::new(6.2 * scale, 0.0));
        painter.add(egui::Shape::line(shackle, stroke));
        painter.rect_stroke(body, (3.0 * scale).round() as u8, stroke, StrokeKind::Middle);
        let key = body.center() - Vec2::new(0.0, scale);
        painter.circle_filled(key, 1.8 * scale, Color32::WHITE);
        painter.line_segment([key, key + Vec2::new(0.0, 3.5 * scale)], stroke);
    } else if connecting {
        for idx in 0..3 {
            let phase = ((time * 4.2 - idx as f64 * 0.72).sin() as f32) * 0.5 + 0.5;
            let dx = (idx as f32 - 1.0) * 7.6 * scale;
            let dot_r = (2.3 + phase * 1.0) * scale;
            let col = lerp_color(status_color, Color32::WHITE, 0.35 + phase * 0.55);
            let a = (95.0 + phase * 160.0) as u8;
            painter.circle_filled(Pos2::new(center.x + dx, center.y), dot_r, with_alpha(col, a));
        }
    } else {
        // Bold geometric power icon: r = 12px * scale, 280° open circle + clean vertical top stem
        let pr = 12.0 * scale;
        let sw = 2.3 * scale;
        let cap_r = sw * 0.48;
        let hover_col = lerp_color(Color32::WHITE, lighten(theme_accent, 1.32), 0.20);
        let p_col = lerp_color(Color32::from_rgb(214, 220, 235), hover_col, hover_t);
        let arc_center = Pos2::new(center.x, center.y + 0.8 * scale);

        let half_gap = 40.0_f32.to_radians(); // 80° top opening -> 280° sweep
        let a_start = -FRAC_PI_2 + half_gap;
        let a_end = -FRAC_PI_2 + TAU - half_gap;
        let segs = 36;
        let mut pts = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let a = a_start + (a_end - a_start) * (i as f32 / segs as f32);
            pts.push(Pos2::new(
                arc_center.x + a.cos() * pr,
                arc_center.y + a.sin() * pr,
            ));
        }
        if let (Some(&start_pt), Some(&end_pt)) = (pts.first(), pts.last()) {
            painter.add(egui::Shape::line(pts, Stroke::new(sw, p_col)));
            painter.circle_filled(start_pt, cap_r, p_col);
            painter.circle_filled(end_pt, cap_r, p_col);
        }

        let stem_top = Pos2::new(center.x, arc_center.y - pr - 2.2 * scale);
        let stem_bot = Pos2::new(center.x, arc_center.y - 1.6 * scale);
        painter.line_segment([stem_top, stem_bot], Stroke::new(sw, p_col));
        painter.circle_filled(stem_top, cap_r, p_col);
        painter.circle_filled(stem_bot, cap_r, p_col);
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
