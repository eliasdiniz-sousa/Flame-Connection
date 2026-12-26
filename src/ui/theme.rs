use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Style,
    TextStyle, Visuals,
};

use crate::core::storage::{ThemeMode, ThemeSettings};

// =============================================================================
// 1. SPACING & GEOMETRY TOKENS
// =============================================================================

pub const RADIUS_SM: u8 = 7;
pub const RADIUS_MD: u8 = 11;
pub const RADIUS_LG: u8 = 14;
pub const RADIUS_PILL: u8 = 99;

pub const SIDEBAR_COLLAPSED: f32 = 64.0;
pub const SIDEBAR_EXPANDED: f32 = 232.0;

// =============================================================================
// 2. DYNAMIC RESOLVED THEME (Escuro, Claro, Personalizado)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTheme {
    pub is_dark: bool,

    // 60% Neutral surfaces
    pub bg_canvas: Color32,
    pub bg_sidebar: Color32,
    pub bg_surface: Color32,
    pub bg_elevated: Color32,
    pub bg_input: Color32,
    pub bg_hover: Color32,
    pub bg_overlay: Color32,

    pub border_subtle: Color32,
    pub border_highlight: Color32,

    // 30% Calibrated typography
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,

    // 10% Brand / Custom accent + paired On-Accent
    pub accent_primary: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub on_accent: Color32,
    pub accent_subtle: Color32,
    pub accent_border: Color32,

    // Semantic status colors (WCAG AA calibrated for dark & light)
    pub success: Color32,
    pub success_bg: Color32,
    pub success_border: Color32,

    pub warning: Color32,
    pub warning_bg: Color32,
    pub warning_border: Color32,

    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_border: Color32,

    pub info: Color32,
    pub info_bg: Color32,
}

impl ResolvedTheme {
    pub fn from_settings(s: &ThemeSettings) -> Self {
        match s.mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
            ThemeMode::Custom => {
                Self::custom(s.accent_rgb, s.bg_rgb, s.surface_rgb, s.custom_base_dark)
            }
        }
    }

    /// Returns `Some(rgb)` when `others/logo-bw.svg` should be tinted, or `None` for the default gradient `logo.svg`.
    pub fn effective_logo_tint(s: &ThemeSettings) -> Option<[u8; 3]> {
        if s.custom_icon_color || s.mode == ThemeMode::Custom {
            Some(s.icon_rgb)
        } else {
            None
        }
    }

    /// Warm-charcoal Flame Connect dark theme.
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg_canvas: Color32::from_rgb(0x0b, 0x0b, 0x0e),
            bg_sidebar: Color32::from_rgb(0x10, 0x11, 0x16),
            bg_surface: Color32::from_rgb(0x16, 0x17, 0x1e),
            bg_elevated: Color32::from_rgb(0x1d, 0x1f, 0x28),
            bg_input: Color32::from_rgb(0x11, 0x12, 0x18),
            bg_hover: Color32::from_rgb(0x25, 0x28, 0x35),
            bg_overlay: Color32::from_rgba_unmultiplied(10, 10, 14, 215),

            border_subtle: Color32::from_rgb(0x23, 0x25, 0x31),
            border_highlight: Color32::from_rgb(0x34, 0x38, 0x4a),

            text_primary: Color32::from_rgb(0xed, 0xed, 0xf1),
            text_secondary: Color32::from_rgb(0x9b, 0x9e, 0xac),
            text_muted: Color32::from_rgb(0x69, 0x6d, 0x7e),

            accent_primary: Color32::from_rgb(0xff, 0x42, 0x00),
            accent_hover: Color32::from_rgb(0xff, 0x62, 0x1a),
            accent_pressed: Color32::from_rgb(0xd4, 0x2e, 0x00),
            on_accent: Color32::from_rgb(0xff, 0xf8, 0xf5),
            accent_subtle: Color32::from_rgba_unmultiplied(255, 66, 0, 28),
            accent_border: Color32::from_rgba_unmultiplied(255, 90, 20, 95),

            success: Color32::from_rgb(0x34, 0xd3, 0x99),
            success_bg: Color32::from_rgba_unmultiplied(52, 211, 153, 24),
            success_border: Color32::from_rgba_unmultiplied(52, 211, 153, 85),

            warning: Color32::from_rgb(0xfb, 0xbf, 0x24),
            warning_bg: Color32::from_rgba_unmultiplied(251, 191, 36, 24),
            warning_border: Color32::from_rgba_unmultiplied(251, 191, 36, 85),

            danger: Color32::from_rgb(0xf8, 0x71, 0x71),
            danger_bg: Color32::from_rgba_unmultiplied(248, 113, 113, 24),
            danger_border: Color32::from_rgba_unmultiplied(248, 113, 113, 95),

            info: Color32::from_rgb(0x60, 0xa5, 0xfa),
            info_bg: Color32::from_rgba_unmultiplied(96, 165, 250, 24),
        }
    }

    /// Warm off-white Flame Connect light theme (WCAG AA >= 4.5:1 calibrated).
    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg_canvas: Color32::from_rgb(0xf5, 0xf5, 0xf7),
            bg_sidebar: Color32::from_rgb(0xed, 0xed, 0xf1),
            bg_surface: Color32::from_rgb(0xff, 0xff, 0xff),
            bg_elevated: Color32::from_rgb(0xf2, 0xf3, 0xf7),
            bg_input: Color32::from_rgb(0xf8, 0xf8, 0xfb),
            bg_hover: Color32::from_rgb(0xe7, 0xe9, 0xf0),
            bg_overlay: Color32::from_rgba_unmultiplied(23, 24, 30, 175),

            border_subtle: Color32::from_rgb(0xdc, 0xdd, 0xe5),
            border_highlight: Color32::from_rgb(0xc6, 0xc9, 0xd6),

            text_primary: Color32::from_rgb(0x17, 0x18, 0x1e),
            text_secondary: Color32::from_rgb(0x4e, 0x52, 0x63),
            text_muted: Color32::from_rgb(0x6b, 0x70, 0x82),

            accent_primary: Color32::from_rgb(0xe8, 0x3b, 0x00),
            accent_hover: Color32::from_rgb(0xff, 0x4f, 0x14),
            accent_pressed: Color32::from_rgb(0xc2, 0x2f, 0x00),
            on_accent: Color32::from_rgb(0xff, 0xf8, 0xf5),
            accent_subtle: Color32::from_rgba_unmultiplied(232, 59, 0, 22),
            accent_border: Color32::from_rgba_unmultiplied(232, 59, 0, 90),

            success: Color32::from_rgb(0x0f, 0x8a, 0x5f),
            success_bg: Color32::from_rgba_unmultiplied(15, 138, 95, 22),
            success_border: Color32::from_rgba_unmultiplied(15, 138, 95, 85),

            warning: Color32::from_rgb(0xb4, 0x69, 0x0e),
            warning_bg: Color32::from_rgba_unmultiplied(180, 105, 14, 22),
            warning_border: Color32::from_rgba_unmultiplied(180, 105, 14, 85),

            danger: Color32::from_rgb(0xc8, 0x28, 0x28),
            danger_bg: Color32::from_rgba_unmultiplied(200, 40, 40, 20),
            danger_border: Color32::from_rgba_unmultiplied(200, 40, 40, 85),

            info: Color32::from_rgb(0x25, 0x63, 0xeb),
            info_bg: Color32::from_rgba_unmultiplied(37, 99, 235, 20),
        }
    }

    /// Custom theme derived smoothly from user-picked RGB colors + dark/light text base.
    pub fn custom(
        accent_rgb: [u8; 3],
        bg_rgb: [u8; 3],
        surface_rgb: [u8; 3],
        base_dark: bool,
    ) -> Self {
        let mut base = if base_dark {
            Self::dark()
        } else {
            Self::light()
        };

        let bg_canvas = Color32::from_rgb(bg_rgb[0], bg_rgb[1], bg_rgb[2]);
        let bg_surface = Color32::from_rgb(surface_rgb[0], surface_rgb[1], surface_rgb[2]);
        let accent_primary = Color32::from_rgb(accent_rgb[0], accent_rgb[1], accent_rgb[2]);

        let lift_target = if base_dark {
            Color32::WHITE
        } else {
            Color32::from_rgb(0x17, 0x18, 0x1e)
        };

        base.is_dark = base_dark;
        base.bg_canvas = bg_canvas;
        base.bg_sidebar = blend(bg_canvas, bg_surface, 0.45);
        base.bg_surface = bg_surface;
        base.bg_elevated = blend(bg_surface, lift_target, if base_dark { 0.06 } else { 0.045 });
        base.bg_input = blend(bg_surface, bg_canvas, 0.55);
        base.bg_hover = blend(base.bg_elevated, lift_target, if base_dark { 0.07 } else { 0.05 });

        base.border_subtle = blend(bg_surface, lift_target, if base_dark { 0.11 } else { 0.12 });
        base.border_highlight = blend(bg_surface, lift_target, if base_dark { 0.20 } else { 0.22 });

        base.accent_primary = accent_primary;
        base.accent_hover = hue_shift_hover(accent_primary, base_dark);
        base.accent_pressed = hue_shift_pressed(accent_primary);
        base.on_accent = contrast_on_color(accent_primary);
        base.accent_subtle = Color32::from_rgba_unmultiplied(
            accent_primary.r(),
            accent_primary.g(),
            accent_primary.b(),
            if base_dark { 30 } else { 24 },
        );
        base.accent_border = Color32::from_rgba_unmultiplied(
            accent_primary.r(),
            accent_primary.g(),
            accent_primary.b(),
            95,
        );

        base
    }

    /// Returns `(bg_color, fg_color)` deterministically from a user's display name,
    /// calibrated for the active dark or light theme.
    pub fn avatar_colors(&self, name: &str) -> (Color32, Color32) {
        const DARK_PALETTE: &[(Color32, Color32)] = &[
            (Color32::from_rgb(0x3a, 0x22, 0x1c), Color32::from_rgb(0xff, 0x86, 0x5c)),
            (Color32::from_rgb(0x1b, 0x33, 0x2c), Color32::from_rgb(0x5e, 0xea, 0xb8)),
            (Color32::from_rgb(0x1c, 0x2a, 0x3e), Color32::from_rgb(0x7d, 0xb8, 0xff)),
            (Color32::from_rgb(0x36, 0x2b, 0x18), Color32::from_rgb(0xfd, 0xc9, 0x5c)),
            (Color32::from_rgb(0x2d, 0x22, 0x3b), Color32::from_rgb(0xc4, 0xa1, 0xff)),
            (Color32::from_rgb(0x38, 0x1e, 0x2b), Color32::from_rgb(0xf9, 0x8a, 0xb7)),
            (Color32::from_rgb(0x18, 0x31, 0x36), Color32::from_rgb(0x67, 0xd8, 0xe8)),
            (Color32::from_rgb(0x2b, 0x33, 0x1c), Color32::from_rgb(0xb4, 0xe0, 0x6c)),
        ];
        const LIGHT_PALETTE: &[(Color32, Color32)] = &[
            (Color32::from_rgb(0xfd, 0xe8, 0xe0), Color32::from_rgb(0xb8, 0x33, 0x0a)),
            (Color32::from_rgb(0xdc, 0xf5, 0xec), Color32::from_rgb(0x0d, 0x73, 0x4f)),
            (Color32::from_rgb(0xdf, 0xec, 0xfd), Color32::from_rgb(0x1d, 0x4e, 0xb8)),
            (Color32::from_rgb(0xfc, 0xf0, 0xd4), Color32::from_rgb(0x9a, 0x58, 0x08)),
            (Color32::from_rgb(0xec, 0xe4, 0xfc), Color32::from_rgb(0x62, 0x31, 0xb5)),
            (Color32::from_rgb(0xfc, 0xe2, 0xee), Color32::from_rgb(0xa8, 0x22, 0x5d)),
            (Color32::from_rgb(0xd8, 0xf2, 0xf6), Color32::from_rgb(0x0e, 0x6b, 0x7c)),
            (Color32::from_rgb(0xe8, 0xf4, 0xd6), Color32::from_rgb(0x46, 0x6e, 0x12)),
        ];

        let mut hash: u32 = 2166136261;
        for b in name.bytes() {
            hash ^= b as u32;
            hash = hash.wrapping_mul(16777619);
        }
        let palette = if self.is_dark { DARK_PALETTE } else { LIGHT_PALETTE };
        palette[(hash as usize) % palette.len()]
    }

    pub fn hover_row_bg(&self) -> Color32 {
        if self.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 7)
        } else {
            Color32::from_rgba_unmultiplied(20, 22, 32, 9)
        }
    }
}

/// Extracts 1-2 uppercase initials from a display name.
pub fn initials(name: &str) -> String {
    let parts: Vec<&str> = name.split_whitespace().filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        [] => "?".to_string(),
        [single] => single.chars().take(2).collect::<String>().to_uppercase(),
        [first, second, ..] => {
            let mut out = String::new();
            if let Some(c) = first.chars().next() {
                out.push(c);
            }
            if let Some(c) = second.chars().next() {
                out.push(c);
            }
            out.to_uppercase()
        }
    }
}

fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8 };
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

fn hue_shift_hover(c: Color32, is_dark: bool) -> Color32 {
    if is_dark {
        // Lighten slightly toward warm highlight
        blend(c, Color32::from_rgb(0xff, 0xf2, 0xd8), 0.16)
    } else {
        blend(c, Color32::from_rgb(0xff, 0xee, 0xd0), 0.12)
    }
}

fn hue_shift_pressed(c: Color32) -> Color32 {
    // Deepen slightly toward cool shadow
    blend(c, Color32::from_rgb(0x12, 0x0c, 0x1e), 0.22)
}

fn srgb_channel_linear(c: u8) -> f32 {
    let v = c as f32 / 255.0;
    if v <= 0.03928 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(c: Color32) -> f32 {
    0.2126 * srgb_channel_linear(c.r())
        + 0.7152 * srgb_channel_linear(c.g())
        + 0.0722 * srgb_channel_linear(c.b())
}

fn contrast_on_color(bg: Color32) -> Color32 {
    if relative_luminance(bg) < 0.36 {
        Color32::from_rgb(0xff, 0xf8, 0xf5)
    } else {
        Color32::from_rgb(0x14, 0x15, 0x1a)
    }
}

// =============================================================================
// 3. SYSTEM FONT LOADER & THEME APPLICATION
// =============================================================================

fn load_first_existing_font(candidates: &[&str]) -> Option<Vec<u8>> {
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(bytes);
        }
    }
    None
}

pub fn install_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    #[cfg(target_os = "windows")]
    let sans_candidates: &[&str] = &[
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
    ];
    #[cfg(not(target_os = "windows"))]
    let sans_candidates: &[&str] = &[
        "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
        "/usr/share/fonts/TTF/Inter-Regular.ttf",
        "/usr/share/fonts/inter/Inter-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];

    #[cfg(target_os = "windows")]
    let mono_candidates: &[&str] = &[
        "C:\\Windows\\Fonts\\consola.ttf",
        "C:\\Windows\\Fonts\\cour.ttf",
    ];
    #[cfg(not(target_os = "windows"))]
    let mono_candidates: &[&str] = &[
        "/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf",
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    ];

    if let Some(data) = load_first_existing_font(sans_candidates) {
        fonts
            .font_data
            .insert("system-sans".to_owned(), Arc::new(FontData::from_owned(data)));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "system-sans".to_owned());
        }
    }

    if let Some(data) = load_first_existing_font(mono_candidates) {
        fonts
            .font_data
            .insert("system-mono".to_owned(), Arc::new(FontData::from_owned(data)));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.insert(0, "system-mono".to_owned());
        }
    }

    ctx.set_fonts(fonts);
}

pub fn apply_flame_theme(ctx: &egui::Context, t: &ResolvedTheme) {
    let mut style = Style::default();
    let mut visuals = if t.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.window_fill = t.bg_canvas;
    visuals.panel_fill = t.bg_canvas;
    visuals.extreme_bg_color = t.bg_input;
    visuals.faint_bg_color = t.bg_elevated;
    visuals.override_text_color = Some(t.text_primary);
    visuals.hyperlink_color = t.accent_hover;

    visuals.selection.bg_fill = t.accent_subtle;
    visuals.selection.stroke = Stroke::new(1.5, t.accent_primary);

    visuals.widgets.noninteractive.bg_fill = t.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.border_subtle);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(RADIUS_SM);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.text_primary);

    visuals.widgets.inactive.bg_fill = t.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, t.border_subtle);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(RADIUS_SM);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, t.text_primary);

    visuals.widgets.hovered.bg_fill = t.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, t.border_highlight);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(RADIUS_SM);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, t.text_primary);

    visuals.widgets.active.bg_fill = t.accent_pressed;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, t.accent_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(RADIUS_SM);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5, t.on_accent);

    visuals.widgets.open.bg_fill = t.bg_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, t.accent_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(RADIUS_SM);

    visuals.handle_shape = egui::style::HandleShape::Circle;

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.interact_size = egui::vec2(36.0, 28.0);
    style.spacing.scroll = egui::style::ScrollStyle::floating();

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(22.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(13.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );

    let egui_theme = if t.is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui_theme);
    ctx.set_style_of(egui_theme, style);
}
