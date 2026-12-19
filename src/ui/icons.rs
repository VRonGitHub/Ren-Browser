/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Small line icons drawn with egui shapes, so Ren needs no icon font or image assets.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Plus,
    Close,
    Minimize,
    Maximize,
    Restore,
    Puzzle,
    Gear,
    Globe,
    Lock,
    Sidebar,
    Shield,
    Search,
}

/// Paint `icon` centred in `rect`, sized to about 60% of the rect's shorter side.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.30; // half-size of the drawing area
    let stroke = Stroke::new(1.5, color);
    let p = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);
    match icon {
        Icon::Back => {
            painter.line(vec![p(0.15, -0.75), p(-0.6, 0.0), p(0.15, 0.75)], stroke);
            painter.line_segment([p(-0.6, 0.0), p(0.8, 0.0)], stroke);
        },
        Icon::Forward => {
            painter.line(vec![p(-0.15, -0.75), p(0.6, 0.0), p(-0.15, 0.75)], stroke);
            painter.line_segment([p(0.6, 0.0), p(-0.8, 0.0)], stroke);
        },
        Icon::Reload => {
            let r = 0.75;
            arc(painter, c, r * s, -PI * 0.35, PI * 1.45, stroke);
            let end = Vec2::angled(-PI * 0.35) * r * s;
            let tip = c + end;
            painter.line(
                vec![
                    tip + vec2(-0.55 * s, -0.05 * s),
                    tip,
                    tip + vec2(0.0, 0.55 * s),
                ],
                stroke,
            );
        },
        Icon::Close => {
            let k = 0.6;
            painter.line_segment([p(-k, -k), p(k, k)], stroke);
            painter.line_segment([p(k, -k), p(-k, k)], stroke);
        },
        Icon::Plus => {
            painter.line_segment([p(0.0, -0.8), p(0.0, 0.8)], stroke);
            painter.line_segment([p(-0.8, 0.0), p(0.8, 0.0)], stroke);
        },
        Icon::Minimize => {
            painter.line_segment([p(-0.7, 0.0), p(0.7, 0.0)], Stroke::new(1.0, color));
        },
        Icon::Maximize => {
            painter.rect_stroke(
                Rect::from_center_size(c, vec2(1.3 * s, 1.3 * s)),
                1.5,
                Stroke::new(1.0, color),
                egui::StrokeKind::Middle,
            );
        },
        Icon::Restore => {
            let thin = Stroke::new(1.0, color);
            painter.rect_stroke(
                Rect::from_center_size(p(-0.12, 0.12), vec2(1.1 * s, 1.1 * s)),
                1.5,
                thin,
                egui::StrokeKind::Middle,
            );
            painter.line(vec![p(-0.3, -0.55), p(0.6, -0.55), p(0.6, 0.35)], thin);
        },
        Icon::Puzzle => {
            // A jigsaw piece: a rounded square with a knob on the top and right sides.
            let body = Rect::from_center_size(p(-0.12, 0.12), vec2(1.25 * s, 1.25 * s));
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Middle);
            painter.circle(
                pos2(body.center().x, body.top()),
                0.26 * s,
                Color32::TRANSPARENT,
                stroke,
            );
            painter.circle(
                pos2(body.right(), body.center().y),
                0.26 * s,
                Color32::TRANSPARENT,
                stroke,
            );
        },
        Icon::Gear => {
            painter.circle_stroke(c, 0.32 * s, stroke);
            for i in 0..8 {
                let dir = Vec2::angled(i as f32 * TAU / 8.0);
                painter.line_segment([c + dir * 0.55 * s, c + dir * 0.85 * s], Stroke::new(2.0, color));
            }
            painter.circle_stroke(c, 0.6 * s, Stroke::new(1.2, color));
        },
        Icon::Globe => {
            let r = 0.8 * s;
            painter.circle_stroke(c, r, Stroke::new(1.2, color));
            painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], Stroke::new(1.0, color));
            let points: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let t = -PI / 2.0 + PI * i as f32 / 16.0;
                    c + vec2(t.cos() * r * 0.45, t.sin() * r)
                })
                .collect();
            painter.line(points.clone(), Stroke::new(1.0, color));
            painter.line(
                points
                    .into_iter()
                    .map(|q| pos2(2.0 * c.x - q.x, q.y))
                    .collect(),
                Stroke::new(1.0, color),
            );
        },
        Icon::Lock => {
            let body = Rect::from_min_max(p(-0.6, -0.05), p(0.6, 0.8));
            painter.rect_filled(body, 2.0, color);
            arc(painter, p(0.0, -0.1), 0.38 * s, PI, TAU, Stroke::new(1.4, color));
            painter.line_segment([p(-0.38, -0.1), p(-0.38, 0.0)], Stroke::new(1.4, color));
            painter.line_segment([p(0.38, -0.1), p(0.38, 0.0)], Stroke::new(1.4, color));
        },
        Icon::Sidebar => {
            let outer = Rect::from_center_size(c, vec2(1.7 * s, 1.4 * s));
            painter.rect_stroke(outer, 2.5, stroke, egui::StrokeKind::Middle);
            painter.line_segment(
                [pos2(outer.min.x + 0.55 * s, outer.min.y), pos2(outer.min.x + 0.55 * s, outer.max.y)],
                stroke,
            );
        },
        Icon::Shield => {
            let points = vec![
                p(0.0, -0.85),
                p(0.7, -0.55),
                p(0.6, 0.25),
                p(0.0, 0.85),
                p(-0.6, 0.25),
                p(-0.7, -0.55),
            ];
            painter.add(Shape::closed_line(points, stroke));
        },
        Icon::Search => {
            painter.circle_stroke(p(-0.15, -0.15), 0.5 * s, stroke);
            painter.line_segment([p(0.22, 0.22), p(0.75, 0.75)], Stroke::new(1.8, color));
        },
    }
}

/// Stroke an arc from angle `from` to `to` (radians, clockwise from +x in screen space).
pub fn arc(painter: &Painter, center: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) {
    let steps = ((to - from).abs() / (PI / 16.0)).ceil().max(2.0) as usize;
    let points = (0..=steps)
        .map(|i| {
            let t = from + (to - from) * i as f32 / steps as f32;
            center + Vec2::angled(t) * radius
        })
        .collect();
    painter.line(points, stroke);
}

/// A loading spinner: a rotating three-quarter arc.
pub fn spinner(painter: &Painter, rect: Rect, color: Color32, time: f64) {
    let start = (time * 5.0) as f32 % TAU;
    let radius = rect.width().min(rect.height()) * 0.36;
    arc(painter, rect.center(), radius, start, start + PI * 1.4, Stroke::new(1.6, color));
}
