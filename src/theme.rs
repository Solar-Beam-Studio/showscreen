use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Margin, Mesh, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    epaint::{Vertex, WHITE_UV},
    pos2, vec2,
};
use std::sync::Arc;

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    let pr = ((r as u16 * a as u16 + 127) / 255) as u8;
    let pg = ((g as u16 * a as u16 + 127) / 255) as u8;
    let pb = ((b as u16 * a as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(pr, pg, pb, a)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// Complete Linear / Better Stack palette for both Dark (Carbon) and Light (Porcelain).
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub bg_shell: Color32,
    pub bg_chrome: Color32,
    pub bg_card: Color32,
    pub bg_card_elevated: Color32,
    pub bg_well: Color32,
    pub bg_canvas: Color32,
    pub hairline: Color32,
    pub rim: Color32,
    pub rim_top: Color32,
    pub ink_primary: Color32,
    pub ink_secondary: Color32,
    pub ink_muted: Color32,
    pub indigo: Color32,
    pub indigo_text: Color32,
    pub indigo_tint: Color32,
    pub live_dot: Color32,
    pub live_text: Color32,
    pub warn_dot: Color32,
    pub warn_text: Color32,
    pub danger_dot: Color32,
    pub danger_text: Color32,
    pub danger_tint: Color32,
    pub pill_bg: Color32,
    pub pill_ink: Color32,
}

pub const DARK: Palette = Palette {
    dark: true,
    bg_shell: Color32::from_rgb(0x09, 0x0A, 0x0C),
    bg_chrome: Color32::from_rgb(0x0C, 0x0D, 0x10),
    bg_card: Color32::from_rgb(0x11, 0x12, 0x16),
    bg_card_elevated: Color32::from_rgb(0x16, 0x18, 0x1E),
    bg_well: Color32::from_rgb(0x08, 0x09, 0x0B),
    bg_canvas: Color32::from_rgb(0x09, 0x0A, 0x0D),
    hairline: rgba(0xFF, 0xFF, 0xFF, 0x12),
    rim: rgba(0xFF, 0xFF, 0xFF, 0x1C),
    rim_top: rgba(0xFF, 0xFF, 0xFF, 0x24),
    ink_primary: Color32::from_rgb(0xF4, 0xF5, 0xF7),
    ink_secondary: Color32::from_rgb(0x8A, 0x8F, 0x98),
    ink_muted: Color32::from_rgb(0x5E, 0x63, 0x6E),
    indigo: Color32::from_rgb(0x63, 0x66, 0xF1),
    indigo_text: Color32::from_rgb(0xA5, 0xB4, 0xFC),
    indigo_tint: rgba(0x63, 0x66, 0xF1, 0x1C),
    live_dot: Color32::from_rgb(0x34, 0xD3, 0x99),
    live_text: Color32::from_rgb(0x6E, 0xE7, 0xB7),
    warn_dot: Color32::from_rgb(0xF5, 0x9E, 0x0B),
    warn_text: Color32::from_rgb(0xFC, 0xD3, 0x4D),
    danger_dot: Color32::from_rgb(0xF8, 0x71, 0x71),
    danger_text: Color32::from_rgb(0xFC, 0xA5, 0xA5),
    danger_tint: rgba(0xEF, 0x44, 0x44, 0x1A),
    pill_bg: Color32::from_rgb(0x13, 0x15, 0x1B),
    pill_ink: Color32::from_rgb(0xD2, 0xD6, 0xDF),
};

pub const LIGHT: Palette = Palette {
    dark: false,
    bg_shell: Color32::from_rgb(0xF6, 0xF7, 0xF9),
    bg_chrome: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    bg_card: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    bg_card_elevated: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    bg_well: Color32::from_rgb(0xF1, 0xF3, 0xF6),
    bg_canvas: Color32::from_rgb(0xE9, 0xEC, 0xF1),
    hairline: rgba(0x0F, 0x17, 0x2A, 0x14),
    rim: rgba(0x0F, 0x17, 0x2A, 0x20),
    rim_top: rgba(0xFF, 0xFF, 0xFF, 0xEE),
    ink_primary: Color32::from_rgb(0x0F, 0x11, 0x15),
    ink_secondary: Color32::from_rgb(0x57, 0x5E, 0x6B),
    ink_muted: Color32::from_rgb(0x88, 0x90, 0x9E),
    indigo: Color32::from_rgb(0x4F, 0x46, 0xE5),
    indigo_text: Color32::from_rgb(0x43, 0x38, 0xCA),
    indigo_tint: rgba(0x4F, 0x46, 0xE5, 0x14),
    live_dot: Color32::from_rgb(0x10, 0xB9, 0x81),
    live_text: Color32::from_rgb(0x04, 0x78, 0x57),
    warn_dot: Color32::from_rgb(0xD9, 0x77, 0x06),
    warn_text: Color32::from_rgb(0xB4, 0x53, 0x09),
    danger_dot: Color32::from_rgb(0xDC, 0x26, 0x26),
    danger_text: Color32::from_rgb(0xB9, 0x1C, 0x1C),
    danger_tint: rgba(0xDC, 0x26, 0x26, 0x12),
    pill_bg: Color32::from_rgb(0xF8, 0xF9, 0xFB),
    pill_ink: Color32::from_rgb(0x27, 0x2C, 0x36),
};

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => DARK,
        ThemeMode::Light => LIGHT,
    }
}

pub fn font_regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn font_mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "geist_regular".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Geist-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "geist_semibold".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Geist-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "geist_mono".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/GeistMono-Regular.ttf"
        ))),
    );

    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "geist_regular".into());
    fonts.families.insert(
        FontFamily::Name("semibold".into()),
        vec!["geist_semibold".into(), "geist_regular".into()],
    );
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "geist_mono".into());

    ctx.set_fonts(fonts);
}

pub fn apply_mode(ctx: &egui::Context, mode: ThemeMode) {
    let p = palette(mode);
    let egui_theme = if p.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let mut visuals = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = p.bg_shell;
    visuals.window_fill = p.bg_card_elevated;
    visuals.window_stroke = Stroke::new(1.0, p.rim);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.extreme_bg_color = p.bg_well;
    visuals.faint_bg_color = p.bg_card;
    visuals.override_text_color = Some(p.ink_primary);
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0x63, 0x66, 0xF1, 0x3A);
    visuals.selection.stroke = Stroke::new(1.0, p.indigo);
    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.hairline);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink_secondary);
    visuals.widgets.inactive.bg_fill = p.bg_well;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.hairline);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.ink_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.bg_fill = p.bg_card_elevated;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.rim);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.ink_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.bg_fill = p.bg_card_elevated;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.indigo);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.ink_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    ctx.set_theme(egui_theme);
    ctx.set_visuals_of(egui_theme, visuals);

    let mut style = (*ctx.style_of(egui_theme)).clone();
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 6.0);
    ctx.set_style_of(egui_theme, style);
}

pub fn paint_ambient_backdrop(painter: &Painter, rect: Rect, p: Palette) {
    painter.rect_filled(rect, 0.0, p.bg_shell);
    let glow_h = (rect.height() * 0.42).min(260.0);
    let glow_rect = Rect::from_min_size(rect.min, vec2(rect.width(), glow_h));
    if p.dark {
        paint_vertical_gradient_quad(
            painter,
            glow_rect,
            Color32::from_rgba_unmultiplied(0x88, 0x92, 0xB8, 0x10),
            Color32::from_rgba_unmultiplied(0x09, 0x0A, 0x0C, 0x00),
        );
    } else {
        paint_vertical_gradient_quad(
            painter,
            glow_rect,
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xCC),
            Color32::from_rgba_unmultiplied(0xF6, 0xF7, 0xF9, 0x00),
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonTier {
    Primary,
    Secondary,
    Live,
    Danger,
    Amber,
    Ghost,
}

fn paint_vertical_gradient_quad(painter: &Painter, rect: Rect, top: Color32, bot: Color32) {
    if rect.width() <= 0.5 || rect.height() <= 0.5 {
        return;
    }
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex {
        pos: rect.left_top(),
        uv: WHITE_UV,
        color: top,
    });
    mesh.vertices.push(Vertex {
        pos: rect.right_top(),
        uv: WHITE_UV,
        color: top,
    });
    mesh.vertices.push(Vertex {
        pos: rect.right_bottom(),
        uv: WHITE_UV,
        color: bot,
    });
    mesh.vertices.push(Vertex {
        pos: rect.left_bottom(),
        uv: WHITE_UV,
        color: bot,
    });
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(mesh));
}

pub fn paint_rounded_gradient(
    painter: &Painter,
    rect: Rect,
    radius: u8,
    top: Color32,
    bot: Color32,
) {
    let mid = lerp_color(top, bot, 0.5);
    painter.rect_filled(rect, CornerRadius::same(radius), mid);
    let inset_x = (radius as f32 * 0.45).min(rect.width() * 0.25);
    let inner = Rect::from_min_max(
        pos2(rect.left() + inset_x, rect.top() + 1.0),
        pos2(rect.right() - inset_x, rect.bottom() - 1.0),
    );
    paint_vertical_gradient_quad(painter, inner, top, bot);
}

pub fn paint_top_catchlight(painter: &Painter, rect: Rect, inset_x: f32, color: Color32) {
    let y = rect.top() + 1.0;
    let x0 = rect.left() + inset_x;
    let x1 = rect.right() - inset_x;
    if x1 > x0 {
        painter.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, color));
    }
}

pub fn machined_card<R>(
    ui: &mut Ui,
    p: Palette,
    min_height: f32,
    padding: i8,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let res = Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0, p.hairline))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(padding))
        .show(ui, |ui| {
            ui.set_min_height(min_height);
            add_contents(ui)
        });

    let rect = res.response.rect;
    let painter = ui.painter();
    if p.dark {
        paint_top_catchlight(painter, rect, 12.0, p.rim_top);
    } else {
        // Subtle crisp architectural drop hairline under light cards
        painter.line_segment(
            [
                pos2(rect.left() + 10.0, rect.bottom() + 0.8),
                pos2(rect.right() - 10.0, rect.bottom() + 0.8),
            ],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x0F, 0x17, 0x2A, 0x14)),
        );
    }
    res
}

pub fn machined_button(
    ui: &mut Ui,
    p: Palette,
    label: &str,
    tier: ButtonTier,
    size: Vec2,
    font_size: f32,
) -> Response {
    let width = if size.x <= 0.0 {
        let galley =
            ui.painter()
                .layout_no_wrap(label.to_string(), font_semibold(font_size), p.ink_primary);
        (galley.size().x + 26.0).max(58.0)
    } else {
        size.x
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, size.y), Sense::click());
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let draw_rect = if pressed {
        rect.translate(vec2(0.0, 0.5))
    } else {
        rect
    };

    let (top, bot, border, specular, ink) = match (p.dark, tier) {
        // Dark mode primary: crisp architectural off-white
        (true, ButtonTier::Primary) => (
            if hovered {
                Color32::WHITE
            } else {
                Color32::from_rgb(0xF5, 0xF6, 0xF8)
            },
            if hovered {
                Color32::from_rgb(0xEC, 0xEE, 0xF2)
            } else {
                Color32::from_rgb(0xE2, 0xE5, 0xEB)
            },
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x40),
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xC8),
            Color32::from_rgb(0x0B, 0x0C, 0x0E),
        ),
        // Light mode primary: crisp architectural deep obsidian (Vercel / Linear light signature)
        (false, ButtonTier::Primary) => (
            if hovered {
                Color32::from_rgb(0x28, 0x2C, 0x35)
            } else {
                Color32::from_rgb(0x1B, 0x1E, 0x26)
            },
            if hovered {
                Color32::from_rgb(0x17, 0x19, 0x20)
            } else {
                Color32::from_rgb(0x0E, 0x10, 0x15)
            },
            Color32::from_rgb(0x09, 0x0B, 0x0F),
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x2C),
            Color32::WHITE,
        ),
        (true, ButtonTier::Secondary) => (
            if hovered {
                Color32::from_rgb(0x22, 0x24, 0x2B)
            } else {
                Color32::from_rgb(0x1A, 0x1C, 0x22)
            },
            if hovered {
                Color32::from_rgb(0x1B, 0x1D, 0x24)
            } else {
                Color32::from_rgb(0x15, 0x17, 0x1C)
            },
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, if hovered { 0x28 } else { 0x18 }),
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x1E),
            p.ink_primary,
        ),
        (false, ButtonTier::Secondary) => (
            Color32::WHITE,
            if hovered {
                Color32::from_rgb(0xEE, 0xF0, 0xF4)
            } else {
                Color32::from_rgb(0xF5, 0xF6, 0xF8)
            },
            Color32::from_rgba_unmultiplied(0x0F, 0x17, 0x2A, if hovered { 0x30 } else { 0x20 }),
            Color32::WHITE,
            p.ink_primary,
        ),
        (true, ButtonTier::Live) => (
            if hovered {
                Color32::from_rgb(0x14, 0x33, 0x28)
            } else {
                Color32::from_rgb(0x10, 0x28, 0x20)
            },
            if hovered {
                Color32::from_rgb(0x10, 0x2A, 0x21)
            } else {
                Color32::from_rgb(0x0D, 0x21, 0x1B)
            },
            Color32::from_rgba_unmultiplied(0x34, 0xD3, 0x99, 0x48),
            Color32::from_rgba_unmultiplied(0x6E, 0xE7, 0xB7, 0x26),
            p.live_text,
        ),
        (false, ButtonTier::Live) => (
            Color32::from_rgb(0xEC, 0xFD, 0xF5),
            Color32::from_rgb(0xD1, 0xFA, 0xE5),
            Color32::from_rgba_unmultiplied(0x10, 0xB9, 0x81, 0x55),
            Color32::WHITE,
            p.live_text,
        ),
        (true, ButtonTier::Danger) => (
            if hovered {
                Color32::from_rgb(0x34, 0x17, 0x1C)
            } else {
                Color32::from_rgb(0x27, 0x13, 0x17)
            },
            if hovered {
                Color32::from_rgb(0x2A, 0x12, 0x16)
            } else {
                Color32::from_rgb(0x1F, 0x0F, 0x12)
            },
            Color32::from_rgba_unmultiplied(0xF8, 0x71, 0x71, if hovered { 0x62 } else { 0x42 }),
            Color32::from_rgba_unmultiplied(0xFC, 0xA5, 0xA5, 0x22),
            p.danger_text,
        ),
        (false, ButtonTier::Danger) => (
            Color32::from_rgb(0xFE, 0xF2, 0xF2),
            if hovered {
                Color32::from_rgb(0xFE, 0xCA, 0xCA)
            } else {
                Color32::from_rgb(0xFE, 0xE2, 0xE2)
            },
            Color32::from_rgba_unmultiplied(0xDC, 0x26, 0x26, 0x45),
            Color32::WHITE,
            p.danger_text,
        ),
        (true, ButtonTier::Amber) => (
            if hovered {
                Color32::from_rgb(0x33, 0x25, 0x11)
            } else {
                Color32::from_rgb(0x28, 0x1D, 0x0E)
            },
            if hovered {
                Color32::from_rgb(0x29, 0x1E, 0x0E)
            } else {
                Color32::from_rgb(0x20, 0x17, 0x0B)
            },
            Color32::from_rgba_unmultiplied(0xF5, 0x9E, 0x0B, 0x48),
            Color32::from_rgba_unmultiplied(0xFC, 0xD3, 0x4D, 0x22),
            p.warn_text,
        ),
        (false, ButtonTier::Amber) => (
            Color32::from_rgb(0xFF, 0xFB, 0xEB),
            Color32::from_rgb(0xFE, 0xF3, 0xC7),
            Color32::from_rgba_unmultiplied(0xD9, 0x77, 0x06, 0x48),
            Color32::WHITE,
            p.warn_text,
        ),
        (_, ButtonTier::Ghost) => (
            if hovered {
                p.bg_well
            } else {
                Color32::TRANSPARENT
            },
            if hovered {
                p.bg_well
            } else {
                Color32::TRANSPARENT
            },
            if hovered {
                p.hairline
            } else {
                Color32::TRANSPARENT
            },
            Color32::TRANSPARENT,
            if hovered {
                p.ink_primary
            } else {
                p.ink_secondary
            },
        ),
    };

    let painter = ui.painter();
    let radius = if size.y <= 28.0 { 7 } else { 8 };

    if tier != ButtonTier::Ghost || hovered {
        if !pressed {
            let shadow = if p.dark {
                Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x58)
            } else {
                Color32::from_rgba_unmultiplied(0x0F, 0x17, 0x2A, 0x16)
            };
            painter.rect_filled(
                draw_rect.translate(vec2(0.0, 1.0)),
                CornerRadius::same(radius),
                shadow,
            );
        }
        paint_rounded_gradient(painter, draw_rect, radius, top, bot);
        painter.rect_stroke(
            draw_rect,
            CornerRadius::same(radius),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        if !pressed && specular.a() > 0 {
            paint_top_catchlight(painter, draw_rect, 8.0, specular);
        }
    }

    painter.text(
        draw_rect.center(),
        Align2::CENTER_CENTER,
        label,
        font_semibold(font_size),
        ink,
    );

    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Crisp 28x28 theme switch icon button (Sun in dark mode, Moon in light mode).
pub fn theme_toggle_button(ui: &mut Ui, mode: ThemeMode) -> Response {
    let p = palette(mode);
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(7), p.bg_well);
        painter.rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(1.0, p.hairline),
            StrokeKind::Inside,
        );
    }
    let c = rect.center();
    let ink = if hovered {
        p.ink_primary
    } else {
        p.ink_secondary
    };
    let s = Stroke::new(1.4, ink);
    match mode {
        ThemeMode::Dark => {
            // Minimal geometric sun
            painter.circle_stroke(c, 3.6, s);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (sin, cos) = a.sin_cos();
                painter.line_segment(
                    [
                        pos2(c.x + cos * 5.6, c.y + sin * 5.6),
                        pos2(c.x + cos * 7.2, c.y + sin * 7.2),
                    ],
                    s,
                );
            }
        }
        ThemeMode::Light => {
            // Minimal geometric crescent moon
            painter.circle_filled(c, 5.4, ink);
            painter.circle_filled(
                pos2(c.x + 2.6, c.y - 2.0),
                4.6,
                if hovered { p.bg_well } else { p.bg_chrome },
            );
        }
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(match mode {
            ThemeMode::Dark => "Switch to light theme",
            ThemeMode::Light => "Switch to dark theme",
        })
}

pub fn segmented_track<T: Copy + PartialEq>(
    ui: &mut Ui,
    p: Palette,
    options: &[(T, &str)],
    current: T,
    height: f32,
    font_size: f32,
) -> Option<T> {
    let mut clicked = None;
    Frame::new()
        .fill(p.bg_well)
        .stroke(Stroke::new(1.0, p.hairline))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for &(val, label) in options {
                    let active = val == current;
                    let galley = ui.painter().layout_no_wrap(
                        label.to_string(),
                        font_semibold(font_size),
                        p.ink_primary,
                    );
                    let w = galley.size().x + 20.0;
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(w, height - 6.0), Sense::click());
                    let painter = ui.painter();
                    if active {
                        let (t, b, rim) = if p.dark {
                            (
                                Color32::from_rgb(0x23, 0x25, 0x2E),
                                Color32::from_rgb(0x1B, 0x1D, 0x25),
                                p.rim,
                            )
                        } else {
                            (Color32::WHITE, Color32::from_rgb(0xFA, 0xFB, 0xFC), p.rim)
                        };
                        paint_rounded_gradient(painter, rect, 6, t, b);
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(6),
                            Stroke::new(1.0, rim),
                            StrokeKind::Inside,
                        );
                        paint_top_catchlight(painter, rect, 6.0, p.rim_top);
                    } else if resp.hovered() {
                        painter.rect_filled(
                            rect,
                            CornerRadius::same(6),
                            if p.dark {
                                Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x0A)
                            } else {
                                Color32::from_rgba_unmultiplied(0x0F, 0x17, 0x2A, 0x0A)
                            },
                        );
                    }
                    painter.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        label,
                        font_semibold(font_size),
                        if active || resp.hovered() {
                            p.ink_primary
                        } else {
                            p.ink_muted
                        },
                    );
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !active {
                        clicked = Some(val);
                    }
                }
            });
        });
    clicked
}

pub fn recessed_input(
    ui: &mut Ui,
    p: Palette,
    value: &mut String,
    hint: &str,
    height: f32,
    mono: bool,
) -> Response {
    let width = ui.available_width();
    let frame = Frame::new()
        .fill(p.bg_well)
        .stroke(Stroke::new(1.0, p.hairline))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(
            12,
            ((height - 18.0).max(6.0) * 0.5) as i8,
        ));
    let out = frame.show(ui, |ui| {
        ui.set_width((width - 24.0).max(40.0));
        let mut edit = egui::TextEdit::singleline(value)
            .frame(Frame::NONE)
            .hint_text(egui::RichText::new(hint).color(p.ink_muted))
            .text_color(p.ink_primary)
            .desired_width(f32::INFINITY);
        if mono {
            edit = edit.font(font_mono(13.0));
        } else {
            edit = edit.font(font_regular(13.5));
        }
        ui.add(edit)
    });
    if out.inner.has_focus() {
        ui.painter().rect_stroke(
            out.response.rect,
            CornerRadius::same(8),
            Stroke::new(1.5, p.indigo),
            StrokeKind::Inside,
        );
    }
    out.inner
}

/// Exact-width quiet status pill with a glowing dot cleanly on the left.
pub fn status_pill(ui: &mut Ui, p: Palette, dot: Color32, text: &str) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_semibold(11.5), p.pill_ink);
    let w = galley.size().x + 30.0;
    let h = 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(12), p.pill_bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.0, p.hairline),
        StrokeKind::Inside,
    );
    let dot_center = pos2(rect.left() + 11.5, rect.center().y);
    painter.circle_filled(
        dot_center,
        4.6,
        Color32::from_rgba_unmultiplied(dot.r(), dot.g(), dot.b(), 0x38),
    );
    painter.circle_filled(dot_center, 2.8, dot);
    painter.galley(
        pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5),
        galley,
        p.pill_ink,
    );
}

pub fn draw_logo_mark(painter: &Painter, p: Palette, center: Pos2, size: f32) {
    let r = Rect::from_center_size(center, vec2(size, size));
    let top = Color32::from_rgb(0x1E, 0x22, 0x30);
    let bot = Color32::from_rgb(0x0B, 0x0D, 0x14);
    paint_rounded_gradient(painter, r, 6, top, bot);
    painter.rect_stroke(
        r,
        CornerRadius::same(6),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x26)),
        StrokeKind::Inside,
    );
    paint_top_catchlight(
        painter,
        r,
        4.0,
        Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x2E),
    );
    // Back cobalt shared viewport
    let back = Rect::from_min_size(
        pos2(r.left() + size * 0.32, r.top() + size * 0.19),
        vec2(size * 0.50, size * 0.39),
    );
    painter.rect_filled(
        back,
        CornerRadius::same(3),
        Color32::from_rgb(0x64, 0x72, 0xF5),
    );
    // Front pure-white viewport bezel + deep obsidian screen well
    let front = Rect::from_min_size(
        pos2(r.left() + size * 0.17, r.top() + size * 0.42),
        vec2(size * 0.50, size * 0.39),
    );
    painter.rect_filled(front, CornerRadius::same(3), Color32::WHITE);
    let well = front.shrink(size * 0.065);
    painter.rect_filled(
        well,
        CornerRadius::same(2),
        Color32::from_rgb(0x12, 0x15, 0x20),
    );
    // Signature glowing emerald live dot
    let dot_pos = pos2(well.right() - size * 0.075, well.top() + size * 0.075);
    painter.circle_filled(
        dot_pos,
        size * 0.072,
        Color32::from_rgba_unmultiplied(p.live_dot.r(), p.live_dot.g(), p.live_dot.b(), 0x48),
    );
    painter.circle_filled(dot_pos, size * 0.044, Color32::from_rgb(0x2C, 0xE8, 0x89));
}

#[derive(Clone, Copy)]
pub enum IconKind {
    ShareScreen,
    HelpAi,
}

pub fn draw_icon_tile(ui: &mut Ui, p: Palette, accent: Color32, kind: IconKind) {
    let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
    let painter = ui.painter();
    let (top, bot) = if p.dark {
        (
            Color32::from_rgb(0x1C, 0x1E, 0x26),
            Color32::from_rgb(0x14, 0x16, 0x1C),
        )
    } else {
        (Color32::WHITE, Color32::from_rgb(0xF3, 0xF5, 0xF8))
    };
    paint_rounded_gradient(painter, rect, 9, top, bot);
    painter.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, p.rim),
        StrokeKind::Inside,
    );
    paint_top_catchlight(painter, rect, 6.0, p.rim_top);
    let c = rect.center();
    let s = Stroke::new(1.5, p.ink_primary);
    match kind {
        IconKind::ShareScreen => {
            let mon = Rect::from_center_size(c + vec2(0.0, -2.0), vec2(17.0, 11.5));
            painter.rect_stroke(mon, CornerRadius::same(2), s, StrokeKind::Inside);
            painter.line_segment([pos2(c.x - 4.0, c.y + 7.0), pos2(c.x + 4.0, c.y + 7.0)], s);
            painter.line_segment([pos2(c.x, c.y + 4.0), pos2(c.x, c.y + 7.0)], s);
            let arrow = Stroke::new(1.5, accent);
            painter.line_segment([pos2(c.x - 2.8, c.y - 1.2), pos2(c.x, c.y - 4.0)], arrow);
            painter.line_segment([pos2(c.x, c.y - 4.0), pos2(c.x + 2.8, c.y - 1.2)], arrow);
        }
        IconKind::HelpAi => {
            let pts = [
                pos2(c.x - 5.5, c.y - 6.5),
                pos2(c.x - 5.5, c.y + 6.0),
                pos2(c.x - 1.2, c.y + 2.2),
                pos2(c.x + 4.2, c.y + 2.6),
            ];
            for pair in pts.windows(2) {
                painter.line_segment([pair[0], pair[1]], s);
            }
            painter.line_segment([pts[3], pts[0]], s);
            painter.circle_filled(pos2(c.x + 5.5, c.y - 5.0), 2.4, accent);
        }
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| ((x as f32) + ((y as f32) - (x as f32)) * t) as u8;
    Color32::from_rgba_unmultiplied(
        f(a.r(), b.r()),
        f(a.g(), b.g()),
        f(a.b(), b.b()),
        f(a.a(), b.a()),
    )
}
