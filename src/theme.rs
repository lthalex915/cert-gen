use egui::{
    Align2, Color32, CursorIcon, FontId, Margin, Painter, Pos2, Rect, Rounding, Sense, Stroke, Ui,
    Vec2,
};

/// Minimalist studio color tokens matching the `CERT.STUDIO` HTML prototype.
pub mod colors {
    use egui::Color32;

    pub const BG_MAT: Color32 = Color32::from_rgb(244, 244, 245); // #F4F4F5
    pub const BG_SURFACE: Color32 = Color32::from_rgb(255, 255, 255); // #FFFFFF
    pub const BG_SUBTLE: Color32 = Color32::from_rgb(250, 250, 250); // #FAFAFA
    pub const DOT_GRID: Color32 = Color32::from_rgb(212, 212, 216); // #D4D4D8
    pub const LINE: Color32 = Color32::from_rgb(228, 228, 231); // #E4E4E7
    pub const LINE_STRONG: Color32 = Color32::from_rgb(161, 161, 170); // #A1A1AA
    pub const INK: Color32 = Color32::from_rgb(9, 9, 11); // #09090B
    pub const INK_HOVER: Color32 = Color32::from_rgb(39, 39, 42); // #27272A
    pub const TXT_SECONDARY: Color32 = Color32::from_rgb(82, 82, 91); // #52525B
    pub const TXT_MUTED: Color32 = Color32::from_rgb(113, 113, 122); // #71717A
    pub const PAPER_WHITE: Color32 = Color32::from_rgb(255, 255, 255); // #FFFFFF
    pub const PAPER_COTTON: Color32 = Color32::from_rgb(250, 249, 246); // #FAF9F6
    pub const BORDEAUX: Color32 = Color32::from_rgb(127, 29, 29); // #7F1D1D
    pub const ERROR_BG: Color32 = Color32::from_rgb(254, 242, 242); // #FEF2F2
    pub const ERROR_BORDER: Color32 = Color32::from_rgb(254, 202, 202); // #FECACA
    pub const SCRIM: Color32 = Color32::from_rgba_premultiplied(3, 3, 3, 76);
}

/// Accent ink presets matching the HTML prototype swatch selector.
pub const INK_SWATCHES: [(&str, [u8; 3]); 4] = [
    ("Classic Ink", [9, 9, 11]),        // #09090B
    ("Ceremonial Gold", [146, 64, 14]), // #92400E
    ("Forest", [20, 83, 45]),           // #14532D
    ("Bordeaux", [127, 29, 29]),        // #7F1D1D
];

pub const TOP_BAR_HEIGHT: f32 = 52.0;
pub const LEFT_RAIL_WIDTH: f32 = 248.0;
pub const RIGHT_INSPECTOR_WIDTH: f32 = 288.0;
pub const RULER_HEIGHT: f32 = 36.0;
pub const RADIUS_CONTROL: f32 = 4.0;
pub const RADIUS_CARD: f32 = 6.0;

/// Configures `egui` light visuals with crisp monochrome hairline styling.
pub fn apply_studio_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::light();
    visuals.override_text_color = Some(colors::INK);
    visuals.panel_fill = colors::BG_MAT;
    visuals.window_fill = colors::BG_SURFACE;
    visuals.extreme_bg_color = colors::BG_SURFACE;
    visuals.faint_bg_color = colors::BG_SUBTLE;
    visuals.hyperlink_color = colors::INK;
    visuals.warn_fg_color = Color32::from_rgb(146, 64, 14);
    visuals.error_fg_color = colors::BORDEAUX;
    visuals.window_rounding = Rounding::same(RADIUS_CARD);
    visuals.window_stroke = Stroke::new(1.0_f32, colors::LINE);

    // Selection highlights in restrained monochrome.
    visuals.selection.bg_fill = Color32::from_rgb(228, 228, 231);
    visuals.selection.stroke = Stroke::new(1.0_f32, colors::INK);

    // Noninteractive surfaces & borders.
    visuals.widgets.noninteractive.bg_fill = colors::BG_SURFACE;
    visuals.widgets.noninteractive.weak_bg_fill = colors::BG_SUBTLE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors::LINE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors::TXT_SECONDARY);
    visuals.widgets.noninteractive.rounding = Rounding::same(RADIUS_CONTROL);

    // Inactive buttons / inputs.
    visuals.widgets.inactive.bg_fill = colors::BG_SURFACE;
    visuals.widgets.inactive.weak_bg_fill = colors::BG_SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors::LINE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, colors::INK);
    visuals.widgets.inactive.rounding = Rounding::same(RADIUS_CONTROL);

    // Hovered controls.
    visuals.widgets.hovered.bg_fill = colors::BG_SUBTLE;
    visuals.widgets.hovered.weak_bg_fill = colors::BG_MAT;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors::LINE_STRONG);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, colors::INK);
    visuals.widgets.hovered.rounding = Rounding::same(RADIUS_CONTROL);

    // Active / pressed controls.
    visuals.widgets.active.bg_fill = colors::BG_MAT;
    visuals.widgets.active.weak_bg_fill = colors::BG_MAT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, colors::INK);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, colors::INK);
    visuals.widgets.active.rounding = Rounding::same(RADIUS_CONTROL);

    // Open dropdowns/combo boxes.
    visuals.widgets.open.bg_fill = colors::BG_SURFACE;
    visuals.widgets.open.weak_bg_fill = colors::BG_SURFACE;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, colors::INK);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, colors::INK);
    visuals.widgets.open.rounding = Rounding::same(RADIUS_CONTROL);

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.window_margin = Margin::same(16.0);
    style.spacing.interact_size = Vec2::new(36.0, 28.0);
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 5.0,
        handle_min_length: 24.0,
        bar_inner_margin: 2.0,
        bar_outer_margin: 2.0,
        ..egui::style::ScrollStyle::floating()
    };
    ctx.set_style(style);
}

/// Draws the minimalist geometric brand mark from the HTML prototype header.
pub fn draw_brand_mark(painter: &Painter, rect: Rect) {
    let sx = rect.width() / 20.0;
    let sy = rect.height() / 20.0;
    let p = |x: f32, y: f32| Pos2::new(rect.min.x + x * sx, rect.min.y + y * sy);
    let stroke = Stroke::new(1.5_f32, colors::INK);

    painter.rect_stroke(
        Rect::from_min_max(p(1.5, 1.5), p(18.5, 18.5)),
        Rounding::ZERO,
        stroke,
    );
    painter.line_segment([p(5.0, 7.0), p(15.0, 7.0)], stroke);
    painter.line_segment([p(5.0, 11.0), p(11.0, 11.0)], stroke);
    painter.circle_filled(p(13.5, 13.0), 1.6 * sx.min(sy), colors::INK);
}

/// Solid monochrome primary button (`#09090B`, white label, `4px` radius).
pub fn primary_button(ui: &mut Ui, label: &str, height: f32, enabled: bool) -> egui::Response {
    let font = FontId::proportional(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::WHITE);
    let desired = Vec2::new((galley.size().x + 24.0).max(64.0), height);
    let (rect, resp) = ui.allocate_exact_size(
        desired,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );

    let bg = if !enabled {
        colors::LINE_STRONG
    } else if resp.is_pointer_button_down_on() || resp.hovered() {
        colors::INK_HOVER
    } else {
        colors::INK
    };

    ui.painter()
        .rect_filled(rect, Rounding::same(RADIUS_CONTROL), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, Color32::WHITE);

    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Secondary hairline button (`#FFFFFF`, `#E4E4E7` border -> `#09090B` hover).
pub fn secondary_button(ui: &mut Ui, label: &str, height: f32, enabled: bool) -> egui::Response {
    secondary_button_sized(ui, label, None, height, enabled)
}

/// Secondary hairline button with optional fixed width.
pub fn secondary_button_sized(
    ui: &mut Ui,
    label: &str,
    width: Option<f32>,
    height: f32,
    enabled: bool,
) -> egui::Response {
    let font = FontId::proportional(12.0);
    let text_color = if enabled {
        colors::INK
    } else {
        colors::TXT_MUTED
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, text_color);
    let desired_w = width.unwrap_or((galley.size().x + 20.0).max(48.0));
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(desired_w, height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );

    let border = if enabled && resp.hovered() {
        colors::INK
    } else {
        colors::LINE
    };
    let bg = if enabled && resp.is_pointer_button_down_on() {
        colors::BG_MAT
    } else if enabled && resp.hovered() {
        colors::BG_SUBTLE
    } else {
        colors::BG_SURFACE
    };

    ui.painter().rect(
        rect,
        Rounding::same(RADIUS_CONTROL),
        bg,
        Stroke::new(1.0_f32, border),
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, text_color);

    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Draws the dashed safe-area + corner crop marks icon button used in the top bar.
pub fn guides_icon_button(ui: &mut Ui, size: f32, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let bg = if active {
        colors::BG_MAT
    } else if resp.hovered() {
        colors::BG_SUBTLE
    } else {
        colors::BG_SURFACE
    };
    let border = if active {
        colors::INK
    } else if resp.hovered() {
        colors::LINE_STRONG
    } else {
        colors::LINE
    };
    let fg = if active || resp.hovered() {
        colors::INK
    } else {
        colors::TXT_SECONDARY
    };
    ui.painter().rect(
        rect,
        Rounding::same(RADIUS_CONTROL),
        bg,
        Stroke::new(1.0_f32, border),
    );

    let inner = rect.shrink(8.5);
    let s = Stroke::new(1.1_f32, fg);
    draw_dashed_line(
        ui.painter(),
        inner.left_top(),
        inner.right_top(),
        s,
        2.5,
        2.0,
    );
    draw_dashed_line(
        ui.painter(),
        inner.right_top(),
        inner.right_bottom(),
        s,
        2.5,
        2.0,
    );
    draw_dashed_line(
        ui.painter(),
        inner.right_bottom(),
        inner.left_bottom(),
        s,
        2.5,
        2.0,
    );
    draw_dashed_line(
        ui.painter(),
        inner.left_bottom(),
        inner.left_top(),
        s,
        2.5,
        2.0,
    );

    // Subtle outer corner tick marks.
    let t = 2.5;
    let tl = inner.left_top();
    let tr = inner.right_top();
    let bl = inner.left_bottom();
    let br = inner.right_bottom();
    ui.painter().line_segment([tl + Vec2::new(0.0, -t), tl], s);
    ui.painter().line_segment([tl + Vec2::new(-t, 0.0), tl], s);
    ui.painter().line_segment([tr + Vec2::new(0.0, -t), tr], s);
    ui.painter().line_segment([tr + Vec2::new(t, 0.0), tr], s);
    ui.painter().line_segment([bl + Vec2::new(0.0, t), bl], s);
    ui.painter().line_segment([bl + Vec2::new(-t, 0.0), bl], s);
    ui.painter().line_segment([br + Vec2::new(0.0, t), br], s);
    ui.painter().line_segment([br + Vec2::new(t, 0.0), br], s);

    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Subtle icon-style square button (`30x30px`) used for topbar zoom/guides actions.
#[allow(dead_code)]
pub fn square_icon_button(ui: &mut Ui, label: &str, size: f32, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let bg = if active {
        colors::BG_MAT
    } else if resp.hovered() {
        colors::BG_SUBTLE
    } else {
        colors::BG_SURFACE
    };
    let border = if active {
        colors::INK
    } else if resp.hovered() {
        colors::LINE_STRONG
    } else {
        colors::LINE
    };
    let fg = if active || resp.hovered() {
        colors::INK
    } else {
        colors::TXT_SECONDARY
    };
    ui.painter().rect(
        rect,
        Rounding::same(RADIUS_CONTROL),
        bg,
        Stroke::new(1.0_f32, border),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(12.0),
        fg,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Destructive outline button (`#7F1D1D` border & text on hover).
pub fn danger_outline_button(ui: &mut Ui, label: &str, height: f32) -> egui::Response {
    let font = FontId::proportional(12.0);
    let galley_measure =
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), colors::TXT_SECONDARY);
    let desired = Vec2::new((galley_measure.size().x + 22.0).max(60.0), height);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    let border = if resp.hovered() {
        colors::BORDEAUX
    } else {
        colors::LINE
    };
    let fg = if resp.hovered() {
        colors::BORDEAUX
    } else {
        colors::TXT_SECONDARY
    };
    ui.painter().rect(
        rect,
        Rounding::same(RADIUS_CONTROL),
        colors::BG_SURFACE,
        Stroke::new(1.0_f32, border),
    );
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Minimal filter pill/chip button (`全部`, `典禮獎狀`, etc.).
pub fn filter_chip(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let font = FontId::proportional(12.0);
    let fg = if active {
        Color32::WHITE
    } else {
        colors::TXT_SECONDARY
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), fg);
    let desired = Vec2::new(galley.size().x + 24.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    let (bg, border, text_color) = if active {
        (colors::INK, colors::INK, Color32::WHITE)
    } else if resp.hovered() {
        (colors::BG_SURFACE, colors::LINE_STRONG, colors::INK)
    } else {
        (colors::BG_SURFACE, colors::LINE, colors::TXT_SECONDARY)
    };

    ui.painter().rect(
        rect,
        Rounding::same(RADIUS_CONTROL),
        bg,
        Stroke::new(1.0_f32, border),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        text_color,
    );

    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Top navigation underline tab (`52px` tall with `2px` bottom `#09090B` bar when active).
pub fn nav_tab(ui: &mut Ui, label: &str, active: bool) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), colors::INK);
    let desired = Vec2::new(galley.size().x + 28.0, TOP_BAR_HEIGHT);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

    let fg = if active || resp.hovered() {
        colors::INK
    } else {
        colors::TXT_MUTED
    };
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);

    if active {
        let bar = Rect::from_min_max(
            Pos2::new(rect.min.x, rect.max.y - 2.0),
            Pos2::new(rect.max.x, rect.max.y),
        );
        ui.painter().rect_filled(bar, Rounding::ZERO, colors::INK);
    }

    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Left rail underline sub-tab (`40px` tall).
pub fn rail_sub_tab(ui: &mut Ui, label: &str, active: bool, width: f32) -> egui::Response {
    let font = FontId::proportional(12.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    let fg = if active || resp.hovered() {
        colors::INK
    } else {
        colors::TXT_MUTED
    };
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);

    if active {
        let bar = Rect::from_min_max(
            Pos2::new(rect.min.x, rect.max.y - 2.0),
            Pos2::new(rect.max.x, rect.max.y),
        );
        ui.painter().rect_filled(bar, Rounding::ZERO, colors::INK);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Monochrome pill toggle switch matching `.studio-switch` in the HTML prototype.
pub fn studio_switch(ui: &mut Ui, checked: &mut bool) -> egui::Response {
    let desired = Vec2::new(32.0, 18.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }

    let t = ui.ctx().animate_bool(resp.id, *checked);
    let bg = if *checked { colors::INK } else { colors::LINE };
    ui.painter().rect_filled(rect, Rounding::same(9.0), bg);

    let thumb_x = egui::lerp((rect.min.x + 9.0)..=(rect.max.x - 9.0), t);
    let thumb_center = Pos2::new(thumb_x, rect.center().y);
    ui.painter()
        .circle_filled(thumb_center, 7.0, colors::BG_SURFACE);

    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

/// Draws the understated studio dot-grid background (`24px` spacing, `1px` `#D4D4D8` dots).
pub fn draw_dot_grid(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, Rounding::ZERO, colors::BG_MAT);
    let step = 24.0;
    let start_x = rect.min.x + 12.0;
    let start_y = rect.min.y + 12.0;
    let mut y = start_y;
    while y < rect.max.y {
        let mut x = start_x;
        while x < rect.max.x {
            painter.circle_filled(Pos2::new(x, y), 1.0, colors::DOT_GRID);
            x += step;
        }
        y += step;
    }
}

/// Draws the restrained physical A4 paper elevation shadow under `paper_rect`.
pub fn draw_paper_shadow(painter: &Painter, paper_rect: Rect) {
    let ambient = paper_rect.translate(Vec2::new(0.0, 6.0)).expand(2.0);
    painter.rect_filled(
        ambient,
        Rounding::ZERO,
        Color32::from_rgba_unmultiplied(9, 9, 11, 14),
    );
    let contact = paper_rect.translate(Vec2::new(0.0, 1.5)).expand(0.5);
    painter.rect_filled(
        contact,
        Rounding::ZERO,
        Color32::from_rgba_unmultiplied(9, 9, 11, 18),
    );
}

/// Draws 1px corner crop marks outside the certificate paper rect.
pub fn draw_crop_marks(painter: &Painter, paper_rect: Rect) {
    let offset = 10.0;
    let len = 14.0;
    let stroke = Stroke::new(1.0_f32, colors::TXT_MUTED);

    let tl = paper_rect.left_top();
    let tr = paper_rect.right_top();
    let bl = paper_rect.left_bottom();
    let br = paper_rect.right_bottom();

    // Top-left
    painter.line_segment(
        [
            tl + Vec2::new(-offset - len, -offset),
            tl + Vec2::new(-offset, -offset),
        ],
        stroke,
    );
    painter.line_segment(
        [
            tl + Vec2::new(-offset, -offset - len),
            tl + Vec2::new(-offset, -offset),
        ],
        stroke,
    );
    // Top-right
    painter.line_segment(
        [
            tr + Vec2::new(offset, -offset),
            tr + Vec2::new(offset + len, -offset),
        ],
        stroke,
    );
    painter.line_segment(
        [
            tr + Vec2::new(offset, -offset - len),
            tr + Vec2::new(offset, -offset),
        ],
        stroke,
    );
    // Bottom-left
    painter.line_segment(
        [
            bl + Vec2::new(-offset - len, offset),
            bl + Vec2::new(-offset, offset),
        ],
        stroke,
    );
    painter.line_segment(
        [
            bl + Vec2::new(-offset, offset),
            bl + Vec2::new(-offset, offset + len),
        ],
        stroke,
    );
    // Bottom-right
    painter.line_segment(
        [
            br + Vec2::new(offset, offset),
            br + Vec2::new(offset + len, offset),
        ],
        stroke,
    );
    painter.line_segment(
        [
            br + Vec2::new(offset, offset),
            br + Vec2::new(offset, offset + len),
        ],
        stroke,
    );
}

/// Draws a dashed line segment between two points.
pub fn draw_dashed_line(painter: &Painter, a: Pos2, b: Pos2, stroke: Stroke, dash: f32, gap: f32) {
    let delta = b - a;
    let len = delta.length();
    if len <= 0.1 {
        return;
    }
    let dir = delta / len;
    let mut dist = 0.0;
    while dist < len {
        let end = (dist + dash).min(len);
        painter.line_segment([a + dir * dist, a + dir * end], stroke);
        dist += dash + gap;
    }
}

/// Draws the dashed `SAFE 10MM` inner margin rectangle inside `paper_rect`.
pub fn draw_safe_guide(painter: &Painter, paper_rect: Rect) {
    let inset = (paper_rect.width().min(paper_rect.height()) * 0.047).clamp(10.0, 28.0);
    let safe_rect = paper_rect.shrink(inset);
    if safe_rect.width() <= 20.0 || safe_rect.height() <= 20.0 {
        return;
    }
    let stroke = Stroke::new(1.0_f32, colors::LINE_STRONG);
    let tl = safe_rect.left_top();
    let tr = safe_rect.right_top();
    let bl = safe_rect.left_bottom();
    let br = safe_rect.right_bottom();
    draw_dashed_line(painter, tl, tr, stroke, 5.0, 4.0);
    draw_dashed_line(painter, tr, br, stroke, 5.0, 4.0);
    draw_dashed_line(painter, br, bl, stroke, 5.0, 4.0);
    draw_dashed_line(painter, bl, tl, stroke, 5.0, 4.0);

    painter.text(
        Pos2::new(safe_rect.max.x - 6.0, safe_rect.min.y + 4.0),
        Align2::RIGHT_TOP,
        "SAFE 10MM",
        FontId::monospace(9.0),
        colors::TXT_MUTED,
    );
}

/// Draws a miniature seal emblem resembling the HTML prototype's SVG seal.
fn draw_seal(painter: &Painter, center: Pos2, radius: f32, ink: Color32) {
    painter.circle_stroke(center, radius, Stroke::new(1.1_f32, ink));
    painter.circle_stroke(
        center,
        radius * 0.80,
        Stroke::new(
            0.7_f32,
            Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), 150),
        ),
    );
    // Crisp 5-point inner star mark.
    let outer = radius * 0.48;
    let inner = radius * 0.21;
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
        let r = if i % 2 == 0 { outer } else { inner };
        pts.push(Pos2::new(
            center.x + angle.cos() * r,
            center.y + angle.sin() * r,
        ));
    }
    painter.add(egui::Shape::closed_line(pts, Stroke::new(0.9_f32, ink)));
}

/// Draws a miniature signature flourish resembling the HTML prototype's SVG signature.
fn draw_signature_wave(painter: &Painter, rect: Rect, ink: Color32) {
    let w = rect.width();
    let h = rect.height();
    let pt = |x: f32, y: f32| Pos2::new(rect.min.x + x * w, rect.min.y + y * h);
    let pts = vec![
        pt(0.05, 0.80),
        pt(0.16, 0.25),
        pt(0.24, 0.72),
        pt(0.36, 0.22),
        pt(0.46, 0.62),
        pt(0.60, 0.36),
        pt(0.72, 0.60),
        pt(0.84, 0.42),
        pt(0.95, 0.48),
    ];
    painter.add(egui::Shape::line(pts, Stroke::new(1.1_f32, ink)));
}

/// Renders a crisp, architectural certificate mockup inside `rect`, styled after the four layouts
/// defined in the `CERT.STUDIO` HTML prototype (`classic`, `swiss`, `arch`, `seal`).
#[allow(clippy::too_many_arguments)]
pub fn draw_certificate_mockup(
    painter: &Painter,
    rect: Rect,
    template_id: &str,
    ink: Color32,
    paper: Color32,
    sample_name: &str,
    pos_x_ratio: f32,
    pos_y_ratio: f32,
    font_size_ratio: f32,
) {
    let painter = painter.with_clip_rect(rect);
    painter.rect_filled(rect, Rounding::ZERO, paper);

    let w = rect.width();
    let h = rect.height();
    let min_dim = w.min(h);
    let pad = min_dim * 0.085;
    let soft_ink = Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), 105);
    let name_pos = Pos2::new(rect.min.x + w * pos_x_ratio, rect.min.y + h * pos_y_ratio);
    let name_size = (h * font_size_ratio).clamp(11.0, 44.0);
    let meta_size = (min_dim * 0.024).clamp(6.0, 11.0);
    let title_size = (min_dim * 0.058).clamp(8.5, 28.0);
    let sub_size = (min_dim * 0.028).clamp(6.5, 13.0);

    match template_id {
        // 02 / Swiss Grid
        "workshop_landscape" => {
            let left = rect.min.x + pad;
            let right = rect.max.x - pad;
            let top = rect.min.y + pad;
            let bottom = rect.max.y - pad;

            painter.text(
                Pos2::new(left, top),
                Align2::LEFT_TOP,
                "CERT.GEN ACADEMY",
                FontId::monospace(meta_size),
                colors::TXT_SECONDARY,
            );
            painter.text(
                Pos2::new(left, top + meta_size * 1.4),
                Align2::LEFT_TOP,
                "CERTIFICATE OF COMPLETION",
                FontId::proportional(title_size * 0.85),
                ink,
            );
            let serial_rect = Rect::from_min_size(
                Pos2::new(right - w * 0.16, top + 2.0),
                Vec2::new(w * 0.16, meta_size * 2.0),
            );
            painter.rect_stroke(serial_rect, Rounding::ZERO, Stroke::new(0.8_f32, ink));
            painter.text(
                serial_rect.center(),
                Align2::CENTER_CENTER,
                "CRT-2027-001",
                FontId::monospace((meta_size * 0.82).max(5.5)),
                ink,
            );
            painter.line_segment(
                [
                    Pos2::new(left, top + title_size * 1.75),
                    Pos2::new(right, top + title_size * 1.75),
                ],
                Stroke::new(1.3_f32, ink),
            );

            // Left date column.
            painter.text(
                Pos2::new(left, rect.center().y - meta_size),
                Align2::LEFT_TOP,
                "AWARDED TO\n2027-01-01",
                FontId::monospace(meta_size * 0.9),
                colors::TXT_MUTED,
            );

            // Main name at configured ratio.
            painter.text(
                name_pos,
                Align2::CENTER_CENTER,
                sample_name,
                FontId::proportional(name_size),
                ink,
            );
            painter.text(
                Pos2::new(name_pos.x, name_pos.y + name_size * 0.85),
                Align2::CENTER_TOP,
                "課程結業與實務評鑑認證",
                FontId::proportional(sub_size),
                colors::TXT_SECONDARY,
            );

            // Footer line + seal + signature.
            let footer_y = bottom - min_dim * 0.10;
            painter.line_segment(
                [Pos2::new(left, footer_y), Pos2::new(right, footer_y)],
                Stroke::new(0.8_f32, colors::LINE),
            );
            draw_seal(
                &painter,
                Pos2::new(left + min_dim * 0.04, bottom - min_dim * 0.03),
                min_dim * 0.042,
                ink,
            );
            let sig_rect = Rect::from_min_size(
                Pos2::new(right - w * 0.16, bottom - min_dim * 0.085),
                Vec2::new(w * 0.16, min_dim * 0.05),
            );
            draw_signature_wave(&painter, sig_rect, ink);
            painter.line_segment(
                [
                    Pos2::new(sig_rect.min.x, sig_rect.max.y),
                    Pos2::new(sig_rect.max.x, sig_rect.max.y),
                ],
                Stroke::new(0.8_f32, ink),
            );
        }

        // 03 / Architectural Border
        "appreciation_portrait" => {
            let b_off = min_dim * 0.045;
            let b_len = min_dim * 0.065;
            let stroke = Stroke::new(1.5_f32, ink);
            let tl = rect.left_top() + Vec2::splat(b_off);
            let tr = rect.right_top() + Vec2::new(-b_off, b_off);
            let bl = rect.left_bottom() + Vec2::new(b_off, -b_off);
            let br = rect.right_bottom() - Vec2::splat(b_off);

            painter.line_segment([tl, tl + Vec2::new(b_len, 0.0)], stroke);
            painter.line_segment([tl, tl + Vec2::new(0.0, b_len)], stroke);
            painter.line_segment([tr, tr + Vec2::new(-b_len, 0.0)], stroke);
            painter.line_segment([tr, tr + Vec2::new(0.0, b_len)], stroke);
            painter.line_segment([bl, bl + Vec2::new(b_len, 0.0)], stroke);
            painter.line_segment([bl, bl + Vec2::new(0.0, -b_len)], stroke);
            painter.line_segment([br, br + Vec2::new(-b_len, 0.0)], stroke);
            painter.line_segment([br, br + Vec2::new(0.0, -b_len)], stroke);

            painter.text(
                Pos2::new(rect.min.x + pad, rect.min.y + pad),
                Align2::LEFT_TOP,
                "CERT.GEN ACADEMY",
                FontId::monospace(meta_size),
                ink,
            );
            painter.text(
                Pos2::new(rect.max.x - pad, rect.min.y + pad),
                Align2::RIGHT_TOP,
                "ID / CRT-2027-001",
                FontId::monospace(meta_size),
                colors::TXT_MUTED,
            );

            painter.text(
                Pos2::new(rect.center().x, name_pos.y - name_size * 1.15),
                Align2::CENTER_CENTER,
                "CERTIFICATE OF MERIT",
                FontId::monospace(meta_size),
                colors::TXT_MUTED,
            );
            painter.text(
                name_pos,
                Align2::CENTER_CENTER,
                sample_name,
                FontId::proportional(name_size),
                ink,
            );
            let rule_half = w * 0.06;
            let rule_y = name_pos.y + name_size * 0.75;
            painter.line_segment(
                [
                    Pos2::new(rect.center().x - rule_half, rule_y),
                    Pos2::new(rect.center().x + rule_half, rule_y),
                ],
                Stroke::new(1.2_f32, ink),
            );
            painter.text(
                Pos2::new(rect.center().x, rule_y + sub_size * 0.9),
                Align2::CENTER_TOP,
                "表揚狀 · 感謝狀版型",
                FontId::proportional(sub_size),
                colors::TXT_SECONDARY,
            );

            let bottom = rect.max.y - pad;
            draw_seal(
                &painter,
                Pos2::new(rect.center().x, bottom - min_dim * 0.03),
                min_dim * 0.044,
                ink,
            );
            painter.text(
                Pos2::new(rect.min.x + pad, bottom - meta_size),
                Align2::LEFT_BOTTOM,
                "2027-01-01",
                FontId::monospace(meta_size),
                colors::TXT_SECONDARY,
            );
            painter.line_segment(
                [
                    Pos2::new(rect.max.x - pad - w * 0.16, bottom - meta_size * 1.4),
                    Pos2::new(rect.max.x - pad, bottom - meta_size * 1.4),
                ],
                Stroke::new(0.8_f32, colors::LINE_STRONG),
            );
        }

        // 04 / Minimal Seal
        "blank_custom" => {
            let left = rect.min.x + pad * 1.1;
            let top = rect.min.y + pad * 1.1;
            let bottom = rect.max.y - pad * 1.0;

            painter.text(
                Pos2::new(left, top),
                Align2::LEFT_TOP,
                "CERT.GEN STUDIO",
                FontId::monospace(meta_size),
                colors::TXT_MUTED,
            );
            painter.text(
                Pos2::new(left, top + meta_size * 1.6),
                Align2::LEFT_TOP,
                "CERTIFICATE",
                FontId::proportional(title_size * 0.95),
                ink,
            );
            painter.text(
                Pos2::new(name_pos.x, name_pos.y - name_size * 0.95),
                Align2::CENTER_CENTER,
                "THIS CERTIFIES THAT",
                FontId::monospace(meta_size * 0.9),
                colors::TXT_MUTED,
            );
            painter.text(
                name_pos,
                Align2::CENTER_CENTER,
                sample_name,
                FontId::proportional(name_size),
                colors::INK,
            );
            painter.text(
                Pos2::new(name_pos.x, name_pos.y + name_size * 0.8),
                Align2::CENTER_TOP,
                "空白自由排版 · 拖曳定位",
                FontId::proportional(sub_size),
                colors::TXT_SECONDARY,
            );

            let sig_rect = Rect::from_min_size(
                Pos2::new(left + w * 0.18, bottom - min_dim * 0.085),
                Vec2::new(w * 0.16, min_dim * 0.05),
            );
            draw_signature_wave(&painter, sig_rect, ink);
            painter.text(
                Pos2::new(left, bottom - meta_size),
                Align2::LEFT_BOTTOM,
                "2027-01-01",
                FontId::monospace(meta_size),
                colors::TXT_SECONDARY,
            );
            draw_seal(
                &painter,
                Pos2::new(rect.max.x - pad * 1.25, bottom - min_dim * 0.05),
                min_dim * 0.068,
                ink,
            );
        }

        // Default: 01 / Classic Serif (double border, centered)
        _ => {
            let outer = rect.shrink(min_dim * 0.036);
            let inner = rect.shrink(min_dim * 0.049);
            painter.rect_stroke(outer, Rounding::ZERO, Stroke::new(1.6_f32, ink));
            painter.rect_stroke(inner, Rounding::ZERO, Stroke::new(0.8_f32, soft_ink));

            let cx = rect.center().x;
            let top = rect.min.y + pad * 1.05;
            let bottom = rect.max.y - pad * 0.95;

            draw_seal(
                &painter,
                Pos2::new(cx, top + min_dim * 0.035),
                min_dim * 0.042,
                ink,
            );
            painter.text(
                Pos2::new(cx, top + min_dim * 0.095),
                Align2::CENTER_TOP,
                "CERT.GEN ACADEMY",
                FontId::monospace(meta_size),
                ink,
            );
            painter.text(
                Pos2::new(cx, name_pos.y - name_size * 1.72),
                Align2::CENTER_CENTER,
                "CERTIFICATE OF COMPLETION",
                FontId::proportional(title_size * 0.88),
                ink,
            );
            painter.text(
                Pos2::new(cx, name_pos.y - name_size * 0.90),
                Align2::CENTER_CENTER,
                "PRESENTED TO / 頒發予",
                FontId::monospace(meta_size * 0.86),
                colors::TXT_MUTED,
            );
            painter.text(
                name_pos,
                Align2::CENTER_CENTER,
                sample_name,
                FontId::proportional(name_size),
                colors::INK,
            );
            let line_half = (w * 0.14).max(32.0);
            let underline_y = name_pos.y + name_size * 0.68;
            painter.line_segment(
                [
                    Pos2::new(cx - line_half, underline_y),
                    Pos2::new(cx + line_half, underline_y),
                ],
                Stroke::new(1.0_f32, soft_ink),
            );
            painter.text(
                Pos2::new(cx, underline_y + sub_size * 0.72),
                Align2::CENTER_TOP,
                "活動參與及實務結業證書",
                FontId::proportional(sub_size),
                colors::TXT_SECONDARY,
            );

            // Footer row: date | signature | serial
            painter.text(
                Pos2::new(rect.min.x + pad * 1.25, bottom - meta_size * 1.1),
                Align2::LEFT_BOTTOM,
                "DATE\n2027-01-01",
                FontId::monospace(meta_size * 0.9),
                colors::TXT_MUTED,
            );
            let sig_rect = Rect::from_min_size(
                Pos2::new(cx - w * 0.08, bottom - min_dim * 0.085),
                Vec2::new(w * 0.16, min_dim * 0.048),
            );
            draw_signature_wave(&painter, sig_rect, ink);
            painter.line_segment(
                [
                    Pos2::new(sig_rect.min.x, sig_rect.max.y),
                    Pos2::new(sig_rect.max.x, sig_rect.max.y),
                ],
                Stroke::new(0.8_f32, ink),
            );
            painter.text(
                Pos2::new(rect.max.x - pad * 1.25, bottom - meta_size * 1.1),
                Align2::RIGHT_BOTTOM,
                "SERIAL ID\nCRT-2027-001",
                FontId::monospace(meta_size * 0.9),
                colors::TXT_MUTED,
            );
        }
    }
}
