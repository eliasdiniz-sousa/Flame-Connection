use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, Painter, Pos2,
    Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::core::state::ConnectionPath;
use crate::ui::icons::{paint_icon, Icon};
use crate::ui::theme::{self, ResolvedTheme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillVariant {
    Primary,
    Secondary,
    Success,
    Danger,
}

/// Custom-painted elevated surface with a subtle 1px top specular highlight.
pub fn surface_panel(ui: &mut Ui, t: &ResolvedTheme, add_contents: impl FnOnce(&mut Ui)) -> Response {
    let resp = Frame::new()
        .fill(t.bg_surface)
        .stroke(Stroke::new(1.0, t.border_subtle))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        })
        .response;
    if t.is_dark {
        paint_top_highlight(ui.painter(), resp.rect, theme::RADIUS_MD as f32, t);
    }
    resp
}

/// Fixed-size elevated surface with a subtle 1px top highlight.
pub fn surface_panel_sized(
    ui: &mut Ui,
    t: &ResolvedTheme,
    size: Vec2,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    let resp = Frame::new()
        .fill(t.bg_surface)
        .stroke(Stroke::new(1.0, t.border_subtle))
        .corner_radius(CornerRadius::same(theme::RADIUS_MD))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            let inner = Vec2::new((size.x - 28.0).max(120.0), (size.y - 28.0).max(80.0));
            ui.set_min_size(inner);
            ui.set_max_size(inner);
            add_contents(ui);
        })
        .response;
    if t.is_dark {
        paint_top_highlight(ui.painter(), resp.rect, theme::RADIUS_MD as f32, t);
    }
    resp
}

/// Paints a crisp 1px specular top edge highlight inside a rounded rectangle.
pub fn paint_top_highlight(painter: &Painter, rect: Rect, radius: f32, t: &ResolvedTheme) {
    let inset = radius.min(rect.width() * 0.25);
    let y = rect.top() + 0.5;
    painter.line_segment(
        [Pos2::new(rect.left() + inset, y), Pos2::new(rect.right() - inset, y)],
        Stroke::new(1.0, t.border_highlight),
    );
}

/// Paints a subtle horizontal accent strip along the top edge of a header.
pub fn paint_flame_accent_strip(painter: &Painter, rect: Rect, t: &ResolvedTheme) {
    let y = rect.top();
    let h = 2.0;
    let segments = 16;
    let total_w = rect.width().min(280.0);
    let seg_w = total_w / segments as f32;
    let c0 = t.accent_primary;
    let c1 = t.accent_hover;
    for i in 0..segments {
        let f = i as f32 / (segments - 1) as f32;
        let alpha = ((1.0 - f * f) * 210.0) as u8;
        let r = (c0.r() as f32 + (c1.r() as f32 - c0.r() as f32) * f) as u8;
        let g = (c0.g() as f32 + (c1.g() as f32 - c0.g() as f32) * f) as u8;
        let b = (c0.b() as f32 + (c1.b() as f32 - c0.b() as f32) * f) as u8;
        let x0 = rect.left() + i as f32 * seg_w;
        let seg = Rect::from_min_size(Pos2::new(x0, y), Vec2::new(seg_w + 0.5, h));
        painter.rect_filled(seg, 0.0, Color32::from_rgba_unmultiplied(r, g, b, alpha));
    }
}

/// Section header with crisp vector icon, title, and optional count pill.
pub fn section_header(ui: &mut Ui, t: &ResolvedTheme, icon: Icon, title: &str, badge: Option<usize>) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
        paint_icon(ui.painter(), r, icon, t.accent_hover);
        ui.label(
            RichText::new(title)
                .size(13.5)
                .strong()
                .color(t.text_primary),
        );
        if let Some(count) = badge {
            ui.add_space(2.0);
            badge_pill(ui, &count.to_string(), t.text_secondary, t.bg_elevated);
        }
    });
}

/// Compact pill badge.
pub fn badge_pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(theme::RADIUS_PILL))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(fg));
        });
}

/// Deterministic colored avatar circle with initials and optional online status dot.
pub fn avatar_circle(
    ui: &mut Ui,
    t: &ResolvedTheme,
    name: &str,
    diameter: f32,
    status_dot: Option<Color32>,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    let (bg, fg) = t.avatar_colors(name);
    let center = rect.center();
    let radius = diameter * 0.5;

    ui.painter().circle_filled(center, radius, bg);
    ui.painter().circle_stroke(
        center,
        radius - 0.5,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 65)),
    );

    let text = theme::initials(name);
    let font_size = (diameter * 0.40).clamp(9.5, 16.0);
    ui.painter().text(
        center,
        egui::Align2::CENTER_CENTER,
        text,
        FontId::proportional(font_size),
        fg,
    );

    if let Some(dot_col) = status_dot {
        let dot_r = (diameter * 0.16).clamp(3.0, 4.5);
        let dot_pos = Pos2::new(rect.right() - dot_r * 0.85, rect.bottom() - dot_r * 0.85);
        ui.painter().circle_filled(dot_pos, dot_r + 1.5, t.bg_surface);
        ui.painter().circle_filled(dot_pos, dot_r, dot_col);
    }

    resp
}

/// Custom 3-bar visual signal strength indicator for latency/path.
pub fn signal_bars(ui: &mut Ui, t: &ResolvedTheme, rtt_ms: Option<u32>, path: ConnectionPath) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;

        let (active_bars, bar_color) = match rtt_ms {
            Some(ms) if ms < 40 => (3, t.success),
            Some(ms) if ms < 100 => (2, t.warning),
            Some(_) => (1, t.danger),
            None => match path {
                ConnectionPath::Direct => (3, t.success),
                ConnectionPath::Relay => (2, t.warning),
                ConnectionPath::Unknown => (0, t.text_muted),
            },
        };

        let (rect, resp) = ui.allocate_exact_size(Vec2::new(14.0, 12.0), Sense::hover());
        let bar_w = 3.0;
        let gap = 2.0;
        let heights = [4.5, 8.0, 11.5];
        for (i, h) in heights.iter().enumerate() {
            let x = rect.left() + i as f32 * (bar_w + gap);
            let bar_rect =
                Rect::from_min_size(Pos2::new(x, rect.bottom() - h), Vec2::new(bar_w, *h));
            let col = if i < active_bars {
                bar_color
            } else {
                t.border_highlight
            };
            ui.painter().rect_filled(bar_rect, 1.0, col);
        }

        let tip = match rtt_ms {
            Some(ms) => format!("{} • {}ms", path.label(), ms),
            None => path.label().to_string(),
        };
        resp.on_hover_text(tip);

        if let Some(ms) = rtt_ms {
            ui.label(
                RichText::new(format!("{ms}ms"))
                    .monospace()
                    .size(11.0)
                    .color(bar_color),
            );
        } else {
            ui.label(
                RichText::new(path.label())
                    .size(11.0)
                    .color(if path == ConnectionPath::Direct {
                        t.success
                    } else {
                        t.text_muted
                    }),
            );
        }
    });
}

/// Custom-painted rounded pill button with hue-shifted hover/pressed states.
pub fn pill_button(
    ui: &mut Ui,
    t: &ResolvedTheme,
    icon: Option<Icon>,
    label: &str,
    variant: PillVariant,
    min_width: Option<f32>,
    height: f32,
) -> Response {
    let font = FontId::proportional(if height >= 36.0 { 14.0 } else { 12.5 });
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let icon_w = if icon.is_some() { 14.0 + 6.0 } else { 0.0 };
    let pad_x = if height >= 36.0 { 18.0 } else { 12.0 };
    let desired_w = (galley.size().x + icon_w + pad_x * 2.0).max(min_width.unwrap_or(0.0));

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(desired_w, height), Sense::click());
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();

    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let (bg, border, fg) = match variant {
        PillVariant::Primary => {
            let bg = if pressed {
                t.accent_pressed
            } else if hovered {
                t.accent_hover
            } else {
                t.accent_primary
            };
            (bg, Color32::TRANSPARENT, t.on_accent)
        }
        PillVariant::Secondary => {
            let bg = if pressed {
                t.bg_surface
            } else if hovered {
                t.bg_hover
            } else {
                t.bg_elevated
            };
            let b = if hovered {
                t.border_highlight
            } else {
                t.border_subtle
            };
            (bg, b, t.text_primary)
        }
        PillVariant::Success => {
            let bg = if hovered {
                Color32::from_rgba_unmultiplied(t.success.r(), t.success.g(), t.success.b(), 40)
            } else {
                t.success_bg
            };
            (bg, t.success_border, t.success)
        }
        PillVariant::Danger => {
            let bg = if hovered {
                Color32::from_rgba_unmultiplied(t.danger.r(), t.danger.g(), t.danger.b(), 40)
            } else {
                t.danger_bg
            };
            (bg, t.danger_border, t.danger)
        }
    };

    let radius = CornerRadius::same(theme::RADIUS_SM);
    ui.painter().rect_filled(rect, radius, bg);
    if border != Color32::TRANSPARENT {
        ui.painter()
            .rect_stroke(rect, radius, Stroke::new(1.0, border), StrokeKind::Inside);
    } else if variant == PillVariant::Primary {
        ui.painter().line_segment(
            [
                Pos2::new(rect.left() + 8.0, rect.top() + 0.5),
                Pos2::new(rect.right() - 8.0, rect.top() + 0.5),
            ],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 55)),
        );
    }

    let content_w = galley.size().x + icon_w;
    let start_x = rect.center().x - content_w * 0.5;
    let mut cursor_x = start_x;

    if let Some(ic) = icon {
        let ic_rect = Rect::from_center_size(
            Pos2::new(cursor_x + 7.0, rect.center().y),
            Vec2::splat(13.5),
        );
        paint_icon(ui.painter(), ic_rect, ic, fg);
        cursor_x += 20.0;
    }

    let text_pos = Pos2::new(cursor_x, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(text_pos, galley, fg);

    resp
}

/// Custom-painted segmented control track with elevated active pill.
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &ResolvedTheme,
    current: &mut T,
    options: &[(T, Option<Icon>, &str)],
) -> bool {
    let mut changed = false;
    let narrow = ui.available_width() < 390.0;
    let pad_x = if narrow { 12.0 } else { 22.0 };
    let font_size = if narrow { 11.5 } else { 12.5 };

    Frame::new()
        .fill(t.bg_input)
        .stroke(Stroke::new(1.0, t.border_subtle))
        .corner_radius(CornerRadius::same(theme::RADIUS_SM + 2))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for &(val, icon, label) in options {
                    let active = *current == val;
                    let font = FontId::proportional(font_size);
                    let galley = ui
                        .painter()
                        .layout_no_wrap(label.to_string(), font, Color32::WHITE);
                    let show_icon = icon.is_some() && !narrow;
                    let icon_w = if show_icon { 18.0 } else { 0.0 };
                    let w = galley.size().x + icon_w + pad_x;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());

                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }

                    if active {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(theme::RADIUS_SM),
                            if t.is_dark { t.bg_elevated } else { t.bg_surface },
                        );
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(theme::RADIUS_SM),
                            Stroke::new(1.0, t.border_highlight),
                            StrokeKind::Inside,
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(theme::RADIUS_SM),
                            t.hover_row_bg(),
                        );
                    }

                    let fg = if active || resp.hovered() {
                        t.text_primary
                    } else {
                        t.text_secondary
                    };
                    let ic_col = if active { t.accent_hover } else { fg };

                    let content_w = galley.size().x + icon_w;
                    let mut cx = rect.center().x - content_w * 0.5;
                    if show_icon {
                        if let Some(ic) = icon {
                            let ir = Rect::from_center_size(
                                Pos2::new(cx + 6.5, rect.center().y),
                                Vec2::splat(13.0),
                            );
                            paint_icon(ui.painter(), ir, ic, ic_col);
                            cx += 18.0;
                        }
                    }
                    ui.painter().galley(
                        Pos2::new(cx, rect.center().y - galley.size().y * 0.5),
                        galley,
                        fg,
                    );

                    if resp.clicked() && !active {
                        *current = val;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Text input with custom inset surface and crisp focus ring.
pub fn styled_text_input(
    ui: &mut Ui,
    t: &ResolvedTheme,
    value: &mut String,
    hint: &str,
    password: bool,
    monospace: bool,
    width: f32,
) -> Response {
    let mut inner_resp: Option<Response> = None;
    let frame_resp = Frame::new()
        .fill(t.bg_input)
        .corner_radius(CornerRadius::same(theme::RADIUS_SM))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width((width - 20.0).max(60.0));
            let mut edit = egui::TextEdit::singleline(value)
                .frame(Frame::NONE)
                .desired_width(f32::INFINITY)
                .hint_text(RichText::new(hint).color(t.text_muted))
                .password(password);
            if monospace {
                edit = edit.font(egui::TextStyle::Monospace);
            }
            inner_resp = Some(ui.add(edit));
        })
        .response;

    let resp = inner_resp.expect("text edit always rendered");
    let focused = resp.has_focus();
    let hovered = frame_resp.hovered() || resp.hovered();

    let stroke = if focused {
        Stroke::new(1.5, t.accent_primary)
    } else if hovered {
        Stroke::new(1.0, t.border_highlight)
    } else {
        Stroke::new(1.0, t.border_subtle)
    };
    ui.painter().rect_stroke(
        frame_resp.rect,
        CornerRadius::same(theme::RADIUS_SM),
        stroke,
        StrokeKind::Inside,
    );
    if focused {
        ui.painter().rect_stroke(
            frame_resp.rect.expand(1.5),
            CornerRadius::same(theme::RADIUS_SM + 1),
            Stroke::new(1.5, t.accent_subtle),
            StrokeKind::Outside,
        );
    }

    resp
}

/// Compact square icon button with hover highlight and tooltip.
pub fn icon_button(
    ui: &mut Ui,
    t: &ResolvedTheme,
    icon: Icon,
    color: Color32,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), t.bg_hover);
    }
    paint_icon(ui.painter(), rect.shrink(5.5), icon, color);
    resp.on_hover_text(tooltip)
}

/// Sidebar icon-only nav item (collapsed 64px rail).
pub fn nav_icon_only(
    ui: &mut Ui,
    t: &ResolvedTheme,
    icon: Icon,
    tooltip: &str,
    active: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(38.0, 34.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), t.accent_subtle);
        let bar = Rect::from_min_size(
            Pos2::new(rect.left(), rect.top() + 7.0),
            Vec2::new(3.0, rect.height() - 14.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), t.accent_primary);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), t.bg_hover);
    }
    let color = if active { t.accent_hover } else { t.text_secondary };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    paint_icon(ui.painter(), icon_rect, icon, color);
    resp.on_hover_text(tooltip).clicked()
}

/// Sidebar full nav item (expanded 232px sidebar).
pub fn nav_item(
    ui: &mut Ui,
    t: &ResolvedTheme,
    icon: Icon,
    label: &str,
    active: bool,
    badge: Option<usize>,
) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), t.accent_subtle);
        let bar = Rect::from_min_size(
            Pos2::new(rect.left(), rect.top() + 7.0),
            Vec2::new(3.0, rect.height() - 14.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), t.accent_primary);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), t.bg_hover);
    }

    let fg = if active { t.text_primary } else { t.text_secondary };
    let ic_col = if active { t.accent_hover } else { fg };

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Vec2::splat(15.5),
    );
    paint_icon(ui.painter(), icon_rect, icon, ic_col);

    ui.painter().text(
        Pos2::new(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        fg,
    );

    if let Some(count) = badge {
        let badge_rect = Rect::from_center_size(
            Pos2::new(rect.right() - 16.0, rect.center().y),
            Vec2::new(22.0, 18.0),
        );
        ui.painter().rect_filled(
            badge_rect,
            CornerRadius::same(theme::RADIUS_PILL),
            t.bg_elevated,
        );
        ui.painter().text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            count.to_string(),
            FontId::monospace(10.5),
            t.text_secondary,
        );
    }

    resp.clicked()
}

/// Sleek horizontal progress bar for file downloads.
pub fn progress_bar(ui: &mut Ui, t: &ResolvedTheme, fraction: f32, color: Color32) {
    let frac = fraction.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 5.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_PILL), t.bg_input);
    if frac > 0.0 {
        let fill_rect = Rect::from_min_size(
            rect.min,
            Vec2::new((rect.width() * frac).max(5.0), rect.height()),
        );
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(theme::RADIUS_PILL), color);
    }
}

/// Full-window visual overlay shown while dragging files over the Flame Connect window.
pub fn drop_overlay(ctx: &egui::Context, t: &ResolvedTheme, file_count: usize) {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("flame_drop_overlay"))
        .fixed_pos(screen.min)
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, t.bg_overlay);

            let card_w = (rect.width() - 32.0).clamp(240.0, 380.0);
            let card = Rect::from_center_size(rect.center(), Vec2::new(card_w, 160.0));
            ui.painter()
                .rect_filled(card, CornerRadius::same(theme::RADIUS_LG), t.bg_surface);
            ui.painter().rect_stroke(
                card,
                CornerRadius::same(theme::RADIUS_LG),
                Stroke::new(2.0, t.accent_primary),
                StrokeKind::Inside,
            );

            let icon_rect = Rect::from_center_size(
                Pos2::new(card.center().x, card.center().y - 34.0),
                Vec2::splat(32.0),
            );
            paint_icon(ui.painter(), icon_rect, Icon::Upload, t.accent_hover);

            let title = if file_count > 1 {
                format!("Solte {file_count} arquivos para compartilhar na sala")
            } else {
                "Solte para compartilhar na sala".to_string()
            };
            ui.painter().text(
                Pos2::new(card.center().x, card.center().y + 12.0),
                egui::Align2::CENTER_CENTER,
                title,
                FontId::proportional(15.5),
                t.text_primary,
            );
            ui.painter().text(
                Pos2::new(card.center().x, card.center().y + 38.0),
                egui::Align2::CENTER_CENTER,
                "Streaming P2P sob demanda • Verificação BLAKE3",
                FontId::proportional(11.5),
                t.text_secondary,
            );
        });
}

/// File extension badge (e.g., "PDF", "ZIP", "JAR") with harmonious color tint.
pub fn file_ext_badge(ui: &mut Ui, t: &ResolvedTheme, file_name: &str) {
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_uppercase())
        .filter(|s| !s.is_empty() && s.len() <= 4)
        .unwrap_or_else(|| "ARQ".to_string());

    let (bg, fg) = match ext.as_str() {
        "PDF" => (t.danger_bg, t.danger),
        "ZIP" | "TAR" | "GZ" | "7Z" | "RAR" => (t.warning_bg, t.warning),
        "JAR" | "MOD" | "MC" => (t.accent_subtle, t.accent_hover),
        "PNG" | "JPG" | "JPEG" | "WEBP" | "SVG" => (t.success_bg, t.success),
        _ => (t.info_bg, t.info),
    };

    let (rect, _) = ui.allocate_exact_size(Vec2::new(36.0, 26.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), bg);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        ext,
        FontId::monospace(10.0),
        fg,
    );
}

pub fn field_label(ui: &mut Ui, t: &ResolvedTheme, text: &str) {
    ui.label(
        RichText::new(text)
            .size(12.0)
            .strong()
            .color(t.text_secondary),
    );
    ui.add_space(3.0);
}

pub fn guide_step(ui: &mut Ui, t: &ResolvedTheme, num: &str, text: &str) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        ui.painter()
            .circle_filled(r.center(), 9.5, t.accent_subtle);
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            num,
            FontId::monospace(10.5),
            t.accent_hover,
        );
        ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
            ui.label(RichText::new(text).size(12.5).color(t.text_secondary));
        });
    });
}

/// Mobile bottom navigation bar item (centered vector icon + crisp caption + optional count badge).
pub fn bottom_nav_item(
    ui: &mut Ui,
    t: &ResolvedTheme,
    icon: Icon,
    label: &str,
    active: bool,
    badge: Option<usize>,
    width: f32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(44.0), 42.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if active {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(3.0, 2.0)),
            CornerRadius::same(theme::RADIUS_SM),
            t.accent_subtle,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(3.0, 2.0)),
            CornerRadius::same(theme::RADIUS_SM),
            t.hover_row_bg(),
        );
    }

    let ic_col = if active { t.accent_hover } else { t.text_secondary };
    let txt_col = if active { t.text_primary } else { t.text_muted };

    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + 14.0),
        Vec2::splat(16.0),
    );
    paint_icon(ui.painter(), icon_rect, icon, ic_col);

    ui.painter().text(
        Pos2::new(rect.center().x, rect.bottom() - 9.0),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(10.0),
        txt_col,
    );

    if let Some(count) = badge {
        if count > 0 {
            let b_center = Pos2::new(rect.center().x + 12.0, rect.top() + 8.0);
            ui.painter()
                .circle_filled(b_center, 7.0, t.accent_primary);
            ui.painter().text(
                b_center,
                egui::Align2::CENTER_CENTER,
                count.min(99).to_string(),
                FontId::monospace(8.5),
                t.on_accent,
            );
        }
    }

    resp.clicked()
}
