use std::f32::consts::PI;

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Power,
    Plus,
    Link,
    Users,
    Gamepad,
    Chat,
    Shield,
    Copy,
    Check,
    Edit,
    Eye,
    EyeOff,
    Warning,
    Kick,
    Ban,
    Paperclip,
    Send,
    Reply,
    File,
    Download,
    Upload,
    Folder,
    Close,
    Activity,
    Settings,
    Palette,
    Sliders,
    RotateCcw,
    ArrowLeft,
}

/// Draws a uniform 1.5px-stroke vector icon inside `rect`.
pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.42;
    let stroke = Stroke::new(1.5, color);

    match icon {
        Icon::Power => {
            painter.line_segment(
                [Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y - r * 0.1)],
                stroke,
            );
            paint_arc(painter, c, r * 0.85, -PI * 0.25, PI * 1.25, stroke, 16);
        }
        Icon::Plus => {
            painter.line_segment(
                [Pos2::new(c.x - r * 0.78, c.y), Pos2::new(c.x + r * 0.78, c.y)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x, c.y - r * 0.78), Pos2::new(c.x, c.y + r * 0.78)],
                stroke,
            );
        }
        Icon::Link => {
            let p1 = Rect::from_center_size(
                Pos2::new(c.x - r * 0.34, c.y + r * 0.1),
                Vec2::new(r * 0.88, r * 0.62),
            );
            let p2 = Rect::from_center_size(
                Pos2::new(c.x + r * 0.34, c.y - r * 0.1),
                Vec2::new(r * 0.88, r * 0.62),
            );
            painter.rect_stroke(p1, r * 0.3, stroke, egui::StrokeKind::Middle);
            painter.rect_stroke(p2, r * 0.3, stroke, egui::StrokeKind::Middle);
        }
        Icon::Users => {
            painter.circle_stroke(Pos2::new(c.x, c.y - r * 0.35), r * 0.34, stroke);
            paint_arc(
                painter,
                Pos2::new(c.x, c.y + r * 0.85),
                r * 0.72,
                PI * 1.15,
                PI * 1.85,
                stroke,
                12,
            );
        }
        Icon::Gamepad => {
            let body = Rect::from_center_size(c, Vec2::new(r * 1.85, r * 1.15));
            painter.rect_stroke(body, r * 0.45, stroke, egui::StrokeKind::Middle);
            painter.line_segment(
                [Pos2::new(c.x - r * 0.55, c.y), Pos2::new(c.x - r * 0.2, c.y)],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.375, c.y - r * 0.18),
                    Pos2::new(c.x - r * 0.375, c.y + r * 0.18),
                ],
                stroke,
            );
            painter.circle_filled(Pos2::new(c.x + r * 0.38, c.y - r * 0.12), 1.3, color);
            painter.circle_filled(Pos2::new(c.x + r * 0.55, c.y + r * 0.12), 1.3, color);
        }
        Icon::Chat => {
            let box_rect = Rect::from_center_size(
                Pos2::new(c.x, c.y - r * 0.12),
                Vec2::new(r * 1.65, r * 1.25),
            );
            painter.rect_stroke(box_rect, r * 0.28, stroke, egui::StrokeKind::Middle);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.35, box_rect.bottom()),
                    Pos2::new(c.x - r * 0.55, box_rect.bottom() + r * 0.36),
                ],
                stroke,
            );
        }
        Icon::Shield => {
            let pts = vec![
                Pos2::new(c.x, c.y - r * 0.92),
                Pos2::new(c.x + r * 0.78, c.y - r * 0.56),
                Pos2::new(c.x + r * 0.68, c.y + r * 0.15),
                Pos2::new(c.x, c.y + r * 0.95),
                Pos2::new(c.x - r * 0.68, c.y + r * 0.15),
                Pos2::new(c.x - r * 0.78, c.y - r * 0.56),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::Copy => {
            let back = Rect::from_min_max(
                Pos2::new(c.x - r * 0.72, c.y - r * 0.78),
                Pos2::new(c.x + r * 0.32, c.y + r * 0.28),
            );
            let front = Rect::from_min_max(
                Pos2::new(c.x - r * 0.32, c.y - r * 0.32),
                Pos2::new(c.x + r * 0.72, c.y + r * 0.78),
            );
            painter.rect_stroke(back, 2.0, Stroke::new(1.3, color), egui::StrokeKind::Middle);
            painter.rect_filled(front, 2.0, Color32::from_rgba_unmultiplied(16, 17, 22, 230));
            painter.rect_stroke(front, 2.0, stroke, egui::StrokeKind::Middle);
        }
        Icon::Check => {
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.7, c.y + r * 0.05),
                    Pos2::new(c.x - r * 0.18, c.y + r * 0.55),
                ],
                Stroke::new(1.8, color),
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.18, c.y + r * 0.55),
                    Pos2::new(c.x + r * 0.72, c.y - r * 0.48),
                ],
                Stroke::new(1.8, color),
            );
        }
        Icon::Edit => {
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.65, c.y + r * 0.62),
                    Pos2::new(c.x + r * 0.52, c.y - r * 0.55),
                ],
                Stroke::new(1.6, color),
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.72, c.y + r * 0.72),
                    Pos2::new(c.x - r * 0.35, c.y + r * 0.65),
                ],
                Stroke::new(1.3, color),
            );
        }
        Icon::Eye => {
            paint_arc(
                painter,
                Pos2::new(c.x, c.y + r * 0.55),
                r * 1.0,
                PI * 1.2,
                PI * 1.8,
                stroke,
                10,
            );
            paint_arc(
                painter,
                Pos2::new(c.x, c.y - r * 0.55),
                r * 1.0,
                PI * 0.2,
                PI * 0.8,
                stroke,
                10,
            );
            painter.circle_filled(c, r * 0.24, color);
        }
        Icon::EyeOff => {
            paint_arc(
                painter,
                Pos2::new(c.x, c.y + r * 0.55),
                r * 1.0,
                PI * 1.2,
                PI * 1.8,
                stroke,
                10,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.75, c.y + r * 0.65),
                    Pos2::new(c.x + r * 0.75, c.y - r * 0.65),
                ],
                stroke,
            );
        }
        Icon::Warning => {
            let tri = vec![
                Pos2::new(c.x, c.y - r * 0.85),
                Pos2::new(c.x + r * 0.9, c.y + r * 0.72),
                Pos2::new(c.x - r * 0.9, c.y + r * 0.72),
            ];
            painter.add(egui::Shape::closed_line(tri, stroke));
            painter.line_segment(
                [Pos2::new(c.x, c.y - r * 0.28), Pos2::new(c.x, c.y + r * 0.2)],
                stroke,
            );
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.45), 1.2, color);
        }
        Icon::Kick | Icon::Close => {
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.58, c.y - r * 0.58),
                    Pos2::new(c.x + r * 0.58, c.y + r * 0.58),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.58, c.y - r * 0.58),
                    Pos2::new(c.x - r * 0.58, c.y + r * 0.58),
                ],
                stroke,
            );
        }
        Icon::Ban => {
            painter.circle_stroke(c, r * 0.8, stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.56, c.y + r * 0.56),
                    Pos2::new(c.x + r * 0.56, c.y - r * 0.56),
                ],
                stroke,
            );
        }
        Icon::Paperclip => {
            let pts = vec![
                Pos2::new(c.x + r * 0.45, c.y - r * 0.15),
                Pos2::new(c.x - r * 0.25, c.y + r * 0.55),
                Pos2::new(c.x - r * 0.65, c.y + r * 0.15),
                Pos2::new(c.x + r * 0.25, c.y - r * 0.75),
                Pos2::new(c.x + r * 0.72, c.y - r * 0.28),
                Pos2::new(c.x - r * 0.15, c.y + r * 0.60),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        Icon::Send => {
            let pts = vec![
                Pos2::new(c.x - r * 0.8, c.y - r * 0.72),
                Pos2::new(c.x + r * 0.85, c.y),
                Pos2::new(c.x - r * 0.8, c.y + r * 0.72),
                Pos2::new(c.x - r * 0.42, c.y),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.line_segment(
                [Pos2::new(c.x - r * 0.42, c.y), Pos2::new(c.x + r * 0.35, c.y)],
                stroke,
            );
        }
        Icon::Reply => {
            // Arrowhead pointing left-up
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.78, c.y - r * 0.2),
                    Pos2::new(c.x - r * 0.3, c.y - r * 0.65),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.78, c.y - r * 0.2),
                    Pos2::new(c.x - r * 0.3, c.y + r * 0.25),
                ],
                stroke,
            );
            // Stem + curve down
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.72, c.y - r * 0.2),
                    Pos2::new(c.x + r * 0.28, c.y - r * 0.2),
                ],
                stroke,
            );
            paint_arc(
                painter,
                Pos2::new(c.x + r * 0.28, c.y + r * 0.3),
                r * 0.5,
                -PI * 0.5,
                0.0,
                stroke,
                8,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.78, c.y + r * 0.3),
                    Pos2::new(c.x + r * 0.78, c.y + r * 0.65),
                ],
                stroke,
            );
        }
        Icon::File => {
            let pts = vec![
                Pos2::new(c.x - r * 0.62, c.y - r * 0.85),
                Pos2::new(c.x + r * 0.15, c.y - r * 0.85),
                Pos2::new(c.x + r * 0.62, c.y - r * 0.38),
                Pos2::new(c.x + r * 0.62, c.y + r * 0.85),
                Pos2::new(c.x - r * 0.62, c.y + r * 0.85),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.15, c.y - r * 0.85),
                    Pos2::new(c.x + r * 0.15, c.y - r * 0.38),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.15, c.y - r * 0.38),
                    Pos2::new(c.x + r * 0.62, c.y - r * 0.38),
                ],
                stroke,
            );
        }
        Icon::Download => {
            painter.line_segment(
                [Pos2::new(c.x, c.y - r * 0.78), Pos2::new(c.x, c.y + r * 0.32)],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.42, c.y - r * 0.08),
                    Pos2::new(c.x, c.y + r * 0.35),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.42, c.y - r * 0.08),
                    Pos2::new(c.x, c.y + r * 0.35),
                ],
                stroke,
            );
            let tray = vec![
                Pos2::new(c.x - r * 0.78, c.y + r * 0.45),
                Pos2::new(c.x - r * 0.78, c.y + r * 0.78),
                Pos2::new(c.x + r * 0.78, c.y + r * 0.78),
                Pos2::new(c.x + r * 0.78, c.y + r * 0.45),
            ];
            painter.add(egui::Shape::line(tray, stroke));
        }
        Icon::Upload => {
            painter.line_segment(
                [Pos2::new(c.x, c.y + r * 0.35), Pos2::new(c.x, c.y - r * 0.75)],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.42, c.y - r * 0.32),
                    Pos2::new(c.x, c.y - r * 0.76),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.42, c.y - r * 0.32),
                    Pos2::new(c.x, c.y - r * 0.76),
                ],
                stroke,
            );
            let tray = vec![
                Pos2::new(c.x - r * 0.78, c.y + r * 0.45),
                Pos2::new(c.x - r * 0.78, c.y + r * 0.78),
                Pos2::new(c.x + r * 0.78, c.y + r * 0.78),
                Pos2::new(c.x + r * 0.78, c.y + r * 0.45),
            ];
            painter.add(egui::Shape::line(tray, stroke));
        }
        Icon::Folder => {
            let pts = vec![
                Pos2::new(c.x - r * 0.82, c.y - r * 0.65),
                Pos2::new(c.x - r * 0.18, c.y - r * 0.65),
                Pos2::new(c.x + r * 0.04, c.y - r * 0.38),
                Pos2::new(c.x + r * 0.82, c.y - r * 0.38),
                Pos2::new(c.x + r * 0.82, c.y + r * 0.68),
                Pos2::new(c.x - r * 0.82, c.y + r * 0.68),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::Activity => {
            let pts = vec![
                Pos2::new(c.x - r * 0.85, c.y),
                Pos2::new(c.x - r * 0.42, c.y),
                Pos2::new(c.x - r * 0.18, c.y - r * 0.65),
                Pos2::new(c.x + r * 0.18, c.y + r * 0.65),
                Pos2::new(c.x + r * 0.42, c.y),
                Pos2::new(c.x + r * 0.85, c.y),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        Icon::Settings => {
            // Crisp minimal gear: inner circle + outer ring + 6 radial teeth
            painter.circle_stroke(c, r * 0.34, stroke);
            painter.circle_stroke(c, r * 0.68, stroke);
            for i in 0..6 {
                let angle = i as f32 * (PI / 3.0);
                let p0 = Pos2::new(c.x + r * 0.68 * angle.cos(), c.y + r * 0.68 * angle.sin());
                let p1 = Pos2::new(c.x + r * 0.96 * angle.cos(), c.y + r * 0.96 * angle.sin());
                painter.line_segment([p0, p1], Stroke::new(1.8, color));
            }
        }
        Icon::Palette => {
            painter.circle_stroke(c, r * 0.84, stroke);
            painter.circle_filled(Pos2::new(c.x - r * 0.32, c.y - r * 0.28), 1.4, color);
            painter.circle_filled(Pos2::new(c.x + r * 0.05, c.y - r * 0.42), 1.4, color);
            painter.circle_filled(Pos2::new(c.x + r * 0.38, c.y - r * 0.12), 1.4, color);
            painter.circle_filled(Pos2::new(c.x - r * 0.25, c.y + r * 0.22), 1.4, color);
        }
        Icon::Sliders => {
            let y1 = c.y - r * 0.5;
            let y2 = c.y;
            let y3 = c.y + r * 0.5;
            painter.line_segment([Pos2::new(c.x - r * 0.8, y1), Pos2::new(c.x + r * 0.8, y1)], stroke);
            painter.line_segment([Pos2::new(c.x - r * 0.8, y2), Pos2::new(c.x + r * 0.8, y2)], stroke);
            painter.line_segment([Pos2::new(c.x - r * 0.8, y3), Pos2::new(c.x + r * 0.8, y3)], stroke);
            painter.circle_filled(Pos2::new(c.x - r * 0.25, y1), 2.3, color);
            painter.circle_filled(Pos2::new(c.x + r * 0.32, y2), 2.3, color);
            painter.circle_filled(Pos2::new(c.x - r * 0.10, y3), 2.3, color);
        }
        Icon::RotateCcw => {
            paint_arc(painter, c, r * 0.72, -PI * 0.75, PI * 0.85, stroke, 14);
            let tip = Pos2::new(
                c.x + r * 0.72 * (-PI * 0.75).cos(),
                c.y + r * 0.72 * (-PI * 0.75).sin(),
            );
            painter.line_segment([tip, Pos2::new(tip.x + r * 0.38, tip.y - r * 0.06)], stroke);
            painter.line_segment([tip, Pos2::new(tip.x + r * 0.06, tip.y - r * 0.42)], stroke);
        }
        Icon::ArrowLeft => {
            painter.line_segment([Pos2::new(c.x + r * 0.75, c.y), Pos2::new(c.x - r * 0.72, c.y)], stroke);
            painter.line_segment(
                [Pos2::new(c.x - r * 0.72, c.y), Pos2::new(c.x - r * 0.15, c.y - r * 0.56)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - r * 0.72, c.y), Pos2::new(c.x - r * 0.15, c.y + r * 0.56)],
                stroke,
            );
        }
    }
}

fn paint_arc(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    stroke: Stroke,
    steps: usize,
) {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let angle = start_angle + (end_angle - start_angle) * t;
        pts.push(Pos2::new(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        ));
    }
    painter.add(egui::Shape::line(pts, stroke));
}
