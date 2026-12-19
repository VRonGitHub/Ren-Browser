/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Colours, fonts and egui style. Each workspace has a hue; the window background is a soft
//! gradient in that hue, the way Zen colours its workspaces.

use egui::{Color32, FontData, FontDefinitions, FontFamily, Pos2, Rect};

/// Layout constants, in logical points.
pub const SIDEBAR_WIDTH: f32 = 248.0;
pub const MARGIN: f32 = 8.0;
pub const CARD_RADIUS: u8 = 10;
pub const ROW_HEIGHT: f32 = 34.0;
pub const ICON_BUTTON: f32 = 28.0;

#[derive(Clone, Copy)]
pub struct Palette {
    /// Background gradient corners: top-left, top-right, bottom-left, bottom-right.
    pub bg: [Color32; 4],
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub accent: Color32,
    pub field: Color32,
    pub card_border: Color32,
    pub panel: Color32,
    pub panel_border: Color32,
    pub separator: Color32,
    pub danger: Color32,
}

/// HSL to sRGB. `h` in degrees, `s` and `l` in 0..=1.
pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let h = h.rem_euclid(360.0) / 360.0;
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let channel = |mut t: f32| {
        t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Color32::from_rgb(channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0))
}

impl Palette {
    pub fn for_hue(hue: f32) -> Self {
        Self {
            bg: [
                hsl(hue, 0.30, 0.17),
                hsl(hue + 25.0, 0.26, 0.14),
                hsl(hue - 20.0, 0.24, 0.12),
                hsl(hue + 45.0, 0.28, 0.15),
            ],
            text: Color32::from_rgb(0xEC, 0xEC, 0xF1),
            text_dim: Color32::from_rgb(0xA9, 0xAB, 0xB8),
            text_faint: Color32::from_rgb(0x74, 0x77, 0x86),
            hover: Color32::from_white_alpha(14),
            active: Color32::from_white_alpha(30),
            accent: hsl(hue, 0.70, 0.68),
            field: Color32::from_white_alpha(16),
            card_border: Color32::from_white_alpha(18),
            panel: hsl(hue, 0.16, 0.13),
            panel_border: Color32::from_white_alpha(22),
            separator: Color32::from_white_alpha(20),
            danger: Color32::from_rgb(0xF0, 0x6A, 0x6A),
        }
    }

    /// The background colour at `pos` inside `screen`, matching [`paint_background`].
    pub fn bg_at(&self, screen: Rect, pos: Pos2) -> Color32 {
        let u = ((pos.x - screen.min.x) / screen.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - screen.min.y) / screen.height().max(1.0)).clamp(0.0, 1.0);
        let top = lerp_color(self.bg[0], self.bg[1], u);
        let bottom = lerp_color(self.bg[2], self.bg[3], u);
        lerp_color(top, bottom, v)
    }
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Blend two palettes (for the workspace-switch animation).
pub fn lerp_palette(a: &Palette, b: &Palette, t: f32) -> Palette {
    let mut out = *b;
    for i in 0..4 {
        out.bg[i] = lerp_color(a.bg[i], b.bg[i], t);
    }
    out.accent = lerp_color(a.accent, b.accent, t);
    out.panel = lerp_color(a.panel, b.panel, t);
    out
}

/// Fill `screen` with the palette's gradient. A small grid keeps it close to a true bilinear
/// gradient, so [`Palette::bg_at`] matches what is on screen (used for the card's corners).
pub fn paint_background(painter: &egui::Painter, screen: Rect, palette: &Palette) {
    const STEPS: usize = 6;
    let mut mesh = egui::Mesh::default();
    for row in 0..=STEPS {
        for col in 0..=STEPS {
            let pos = Pos2::new(
                screen.min.x + screen.width() * col as f32 / STEPS as f32,
                screen.min.y + screen.height() * row as f32 / STEPS as f32,
            );
            mesh.colored_vertex(pos, palette.bg_at(screen, pos));
        }
    }
    let stride = (STEPS + 1) as u32;
    for row in 0..STEPS as u32 {
        for col in 0..STEPS as u32 {
            let i = row * stride + col;
            mesh.add_triangle(i, i + 1, i + stride);
            mesh.add_triangle(i + 1, i + stride + 1, i + stride);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Use Segoe UI where available (it's what Windows itself uses), keeping egui's bundled fonts
/// as fallbacks for symbols and emoji. Fonts are read from the system, not bundled.
pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let candidates: &[(&str, &str)] = if cfg!(windows) {
        &[
            ("segoe-ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
            ("segoe-ui-symbol", "C:\\Windows\\Fonts\\seguisym.ttf"),
        ]
    } else {
        &[]
    };
    let mut inserted = 0;
    for (name, path) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert((*name).to_owned(), FontData::from_owned(bytes).into());
            if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                family.insert(inserted, (*name).to_owned());
            }
            inserted += 1;
        }
    }
    fonts
}

pub fn apply_style(ctx: &egui::Context, palette: &Palette) {
    ctx.all_styles_mut(|style| {
        style.visuals = egui::Visuals::dark();
        let visuals = &mut style.visuals;
        visuals.override_text_color = Some(palette.text);
        visuals.panel_fill = palette.panel;
        visuals.window_fill = palette.panel;
        visuals.window_stroke = egui::Stroke::new(1.0, palette.panel_border);
        visuals.window_corner_radius = egui::CornerRadius::same(12);
        visuals.menu_corner_radius = egui::CornerRadius::same(10);
        visuals.extreme_bg_color = palette.field;
        visuals.selection.bg_fill = palette.accent.gamma_multiply(0.45);
        visuals.selection.stroke = egui::Stroke::new(1.0, palette.accent);
        visuals.hyperlink_color = palette.accent;
        visuals.widgets.inactive.weak_bg_fill = palette.field;
        visuals.widgets.inactive.bg_fill = palette.field;
        visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(8);
        visuals.widgets.hovered.weak_bg_fill = palette.active;
        visuals.widgets.hovered.bg_fill = palette.active;
        visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(8);
        visuals.widgets.active.corner_radius = egui::CornerRadius::same(8);
        visuals.widgets.open.corner_radius = egui::CornerRadius::same(8);
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, palette.separator);
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.interaction.tooltip_delay = 0.4;
    });
}

/// Ren's window icon, drawn in code (the same mark as `assets/ren.svg`: a white ring on a rounded
/// square with an orange gradient), so no image file is needed.
pub fn window_icon() -> Option<winit::window::Icon> {
    const SIZE: u32 = 64;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let top = Color32::from_rgb(0xff, 0x8a, 0x3d);
    let bottom = Color32::from_rgb(0xf7, 0x4c, 0x00);
    let radius = 14.0f32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Distance outside the rounded square (negative inside).
            let qx = (fx - SIZE as f32 / 2.0).abs() - (SIZE as f32 / 2.0 - radius);
            let qy = (fy - SIZE as f32 / 2.0).abs() - (SIZE as f32 / 2.0 - radius);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
            let alpha = (0.5 - outside).clamp(0.0, 1.0);
            let t = fy / SIZE as f32;
            let mut color = lerp_color(top, bottom, t);
            // A white ring: Ren's mark.
            let d = ((fx - 32.0).powi(2) + (fy - 32.0).powi(2)).sqrt();
            let ring = (1.0 - ((d - 15.0).abs() - 4.0).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            if ring > 0.0 {
                color = lerp_color(color, Color32::WHITE, ring);
            }
            rgba.extend_from_slice(&[color.r(), color.g(), color.b(), (alpha * 255.0) as u8]);
        }
    }
    winit::window::Icon::from_rgba(rgba, SIZE, SIZE).ok()
}

/// Turn a Servo favicon into a small egui texture (large icons are scaled down to save memory).
pub fn favicon_texture(ctx: &egui::Context, image: &servo::Image, name: &str) -> Option<egui::TextureHandle> {
    let (w, h) = (image.width as usize, image.height as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let data = image.data();
    let rgba: Vec<u8> = match image.format {
        servo::PixelFormat::RGBA8 => data.to_vec(),
        servo::PixelFormat::BGRA8 => data.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect(),
        servo::PixelFormat::RGB8 => data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        servo::PixelFormat::K8 => data.iter().flat_map(|&k| [k, k, k, 255]).collect(),
        servo::PixelFormat::KA8 => data.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
    };
    if rgba.len() < w * h * 4 {
        return None;
    }
    let buffer = image::RgbaImage::from_raw(w as u32, h as u32, rgba[..w * h * 4].to_vec())?;
    let buffer = if w > 32 || h > 32 {
        image::imageops::resize(&buffer, 32, 32, image::imageops::FilterType::Triangle)
    } else {
        buffer
    };
    let size = [buffer.width() as usize, buffer.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, buffer.as_raw());
    Some(ctx.load_texture(name, color, egui::TextureOptions::LINEAR))
}
