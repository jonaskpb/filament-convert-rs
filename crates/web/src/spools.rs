//! The picture at the top: filament running from one slicer's spool to the other's.

use std::f32::consts::TAU;

use egui::epaint::CubicBezierShape;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

use crate::theme::{Palette, heading};

/// Seconds for one profile to wind across.
const WIND_TIME: f32 = 1.5;
const TURNS: f32 = 2.5;

/// Animation state. Motion only ever answers something the user did.
pub struct Winder {
    /// 0 = everything on the source spool, 1 = wound across.
    progress: f32,
    colour: Color32,
    pub reduced_motion: bool,
}

impl Winder {
    pub fn new(reduced_motion: bool) -> Self {
        Self {
            progress: 1.0,
            colour: crate::theme::NATURAL_FILAMENT,
            reduced_motion,
        }
    }

    pub fn start(&mut self) {
        self.progress = if self.reduced_motion { 1.0 } else { 0.0 };
    }

    pub fn advance(&mut self, ctx: &egui::Context, target: Color32) {
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        if self.progress < 1.0 {
            self.progress = (self.progress + dt / WIND_TIME).min(1.0);
            ctx.request_repaint();
        }
        if self.colour != target {
            let step = if self.reduced_motion {
                1.0
            } else {
                (dt * 9.0).min(1.0)
            };
            let next = self.colour.lerp_to_gamma(target, step);
            // Rounding can stall just short of the target.
            self.colour = if next == self.colour { target } else { next };
            ctx.request_repaint();
        }
    }

    pub fn colour(&self) -> Color32 {
        self.colour
    }
}

pub struct Labels<'a> {
    pub source: (&'a str, &'a str),
    pub target: (&'a str, &'a str),
}

/// Draws the scene and returns where the direction button belongs.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    p: &Palette,
    winder: &Winder,
    labels: &Labels,
    loaded: bool,
    drop_target: f32,
) -> Pos2 {
    let radius =
        (rect.height() * 0.36).min(rect.width() * if rect.width() < 600.0 { 0.15 } else { 0.12 });
    let text_height = 44.0;
    let y = rect.top() + (rect.height() - text_height) / 2.0;
    let inset = radius + 12.0;
    let left = pos2(rect.left() + inset, y);
    let right = pos2(rect.right() - inset, y);
    let middle = pos2(rect.center().x, y);

    let t = ease(winder.progress);
    let (source_fill, target_fill) = if loaded {
        (0.9 - 0.45 * t, 0.1 + 0.7 * t)
    } else {
        (0.0, 0.0)
    };
    let angle = t * TURNS * TAU;
    let hub = radius * 0.34;
    let wound = |fill: f32| hub + (radius * 0.92 - hub) * fill;

    // The strand leaves the top of one coil, dips into the converter and rises again.
    let tube = (radius * 0.085).clamp(4.0, 7.0);
    let start = left - vec2(0.0, wound(source_fill) - tube / 2.0);
    let end = right - vec2(0.0, wound(target_fill) - tube / 2.0);
    let reach = (middle.x - left.x) * 0.5;
    let halves = [
        [
            start,
            start + vec2(reach, 0.0),
            middle - vec2(reach, 0.0),
            middle,
        ],
        [
            middle,
            middle + vec2(reach, 0.0),
            end - vec2(reach, 0.0),
            end,
        ],
    ];

    let source_radius = radius * (1.0 + 0.06 * drop_target);
    if drop_target > 0.0 {
        painter.circle_stroke(
            left,
            source_radius + 7.0,
            Stroke::new(3.0, p.action.gamma_multiply(drop_target)),
        );
    }
    let colour = winder.colour;
    spool(
        painter,
        left,
        source_radius,
        hub,
        source_fill,
        wound(source_fill),
        angle,
        colour,
        p,
    );
    spool(
        painter,
        right,
        radius,
        hub,
        target_fill,
        wound(target_fill),
        angle,
        colour,
        p,
    );

    for half in halves {
        if loaded {
            let curve = |width: f32, colour: Color32, offset: f32| {
                let points = half.map(|q| q + vec2(0.0, offset));
                CubicBezierShape::from_points_stroke(
                    points,
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(width, colour),
                )
            };
            painter.add(curve(tube + 2.0, edge(colour), 0.0));
            painter.add(curve(tube, colour, 0.0));
            painter.add(curve(tube * 0.25, shine(colour), -tube * 0.2));
        } else {
            let guide = CubicBezierShape::from_points_stroke(
                half,
                false,
                Color32::TRANSPARENT,
                Stroke::NONE,
            )
            .flatten(Some(0.3));
            painter.extend(Shape::dashed_line(
                &guide,
                Stroke::new(1.5, p.line),
                7.0,
                6.0,
            ));
        }
    }

    for (centre, (name, files)) in [(left, labels.source), (right, labels.target)] {
        let name = painter.layout_no_wrap(name.into(), heading(17.0), p.ink);
        let files = painter.layout_no_wrap(files.into(), FontId::proportional(13.0), p.weak);
        let top = centre.y + radius + 12.0;
        for (galley, y) in [(name, top), (files, top + 22.0)] {
            let half = galley.size().x / 2.0;
            // Centre under the spool, but never run off the page.
            let x = centre.x.clamp(rect.left() + half, rect.right() - half);
            let position = Align2::CENTER_TOP
                .anchor_size(pos2(x, y), galley.size())
                .min;
            painter.galley(position, galley, p.ink);
        }
    }
    middle
}

#[expect(
    clippy::too_many_arguments,
    reason = "one drawing helper with one caller"
)]
fn spool(
    painter: &Painter,
    centre: Pos2,
    radius: f32,
    hub: f32,
    fill: f32,
    wound: f32,
    angle: f32,
    colour: Color32,
    p: &Palette,
) {
    painter.circle(centre, radius, p.sheet, Stroke::new(2.0, p.line));
    if fill > 0.0 {
        painter.circle(centre, wound, colour, Stroke::new(1.0, edge(colour)));
        // Individual windings.
        let gap = 5.0;
        let mut r = wound - gap;
        while r > hub + 2.0 {
            painter.circle_stroke(
                centre,
                r,
                Stroke::new(1.0, edge(colour).gamma_multiply(0.45)),
            );
            r -= gap;
        }
    }
    painter.circle(centre, hub, p.ground, Stroke::new(2.0, p.line));
    for spoke in 0..3 {
        let direction = egui::Vec2::angled(angle + TAU * spoke as f32 / 3.0);
        painter.line_segment(
            [centre + direction * hub * 0.35, centre + direction * hub],
            Stroke::new(4.0, p.line),
        );
    }
    painter.circle(centre, hub * 0.35, p.sheet, Stroke::new(2.0, p.line));
}

/// Two opposing arrows. Drawn, because the interface fonts have no such glyph.
pub fn swap_icon(painter: &Painter, centre: Pos2, colour: Color32) {
    let stroke = Stroke::new(2.0, colour);
    for side in [-1.0, 1.0] {
        let y = centre.y + side * 4.5;
        let tip = pos2(centre.x - side * 9.0, y);
        painter.line_segment([pos2(centre.x + side * 9.0, y), tip], stroke);
        for wing in [-4.0, 4.0] {
            painter.line_segment([tip, tip + vec2(side * 4.0, wing)], stroke);
        }
    }
}

/// A darker outline keeps white and transparent filament visible.
pub fn edge(colour: Color32) -> Color32 {
    let brightness = colour.intensity();
    if brightness < 0.12 {
        colour.lerp_to_gamma(Color32::WHITE, 0.4)
    } else {
        colour.lerp_to_gamma(Color32::BLACK, 0.4)
    }
}

fn shine(colour: Color32) -> Color32 {
    colour.lerp_to_gamma(Color32::WHITE, 0.45)
}

fn ease(t: f32) -> f32 {
    egui::emath::easing::cubic_in_out(t)
}
