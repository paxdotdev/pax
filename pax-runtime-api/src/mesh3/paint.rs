//! Opaque base paints for triangle meshes and source-space gradients on extrusions.

use crate::{Axis, Color, LinearGradient};
use std::rc::Rc;

/// Base paint for an opaque solid. A section gradient follows the source leaf through its sweep.
#[derive(Clone, Debug, PartialEq)]
pub enum OpaqueMeshPaint {
    /// One color for every triangle.
    Solid(Color),
    /// Paint in the original cross-section, shared by both caps and all walls.
    LinearGradient(Rc<SectionLinearGradient>),
}

impl From<Color> for OpaqueMeshPaint {
    fn from(color: Color) -> Self {
        Self::Solid(color)
    }
}

/// A linear gradient resolved in the source leaf's unscaled logical bounds.
#[derive(Debug, PartialEq)]
pub struct SectionLinearGradient {
    /// Gradient origin relative to the scale pivot, in half-width and half-height units.
    pub origin: [f32; 2],
    /// Dotting the displacement from the origin with this vector gives the distance
    /// along the gradient in logical pixels, including on non-square sections.
    pub axis: [f32; 2],
    stops: Vec<(f32, Color)>,
}

impl SectionLinearGradient {
    /// Resolves an opaque gradient with ordered stops. The GPU samples the first eight
    /// stops, matching vector paint. Coincident stops preserve a hard color boundary.
    pub fn resolve(gradient: &LinearGradient, bounds: (f64, f64)) -> Option<Self> {
        Self::resolve_with_offset(gradient, bounds, [0.; 2])
    }

    /// Resolves an opaque gradient for a section whose paint bounds are offset from the pivot.
    /// The offset locates the center of the paint bounds in half-width and half-height units.
    pub fn resolve_with_offset(
        gradient: &LinearGradient,
        bounds: (f64, f64),
        offset: [f64; 2],
    ) -> Option<Self> {
        let (w, h) = bounds;
        if !(w > 0. && h > 0.) || gradient.stops.len() < 2 {
            return None;
        }
        let x = gradient.start.0.evaluate(bounds, Axis::X);
        let y = gradient.start.1.evaluate(bounds, Axis::Y);
        let dx = gradient.end.0.evaluate(bounds, Axis::X) - x;
        let dy = gradient.end.1.evaluate(bounds, Axis::Y) - y;
        let length = dx.hypot(dy);
        if !length.is_finite() || length <= f64::from(f32::EPSILON) {
            return None;
        }
        let origin = [
            (2. * x / w - 1. + offset[0]) as f32,
            (2. * y / h - 1. + offset[1]) as f32,
        ];
        let axis = [
            (dx / length * w * 0.5) as f32,
            (dy / length * h * 0.5) as f32,
        ];
        if !origin.iter().chain(&axis).all(|v| v.is_finite()) {
            return None;
        }
        let mut stops = Vec::with_capacity(gradient.stops.len().min(8));
        let mut previous = f32::NEG_INFINITY;
        for stop in &gradient.stops {
            let distance = stop.position.evaluate((length, 0.), Axis::X) as f32;
            let rgba = stop.color.to_rgba_0_1();
            if !distance.is_finite()
                || distance < previous
                || rgba[3] != 1.
                || !rgba.iter().all(|v| v.is_finite())
            {
                return None;
            }
            if stops.len() < 8 {
                stops.push((distance, stop.color.clone()));
            }
            previous = distance;
        }
        Some(Self {
            origin,
            axis,
            stops,
        })
    }

    /// Ordered distances along the source gradient and their opaque colors.
    pub fn stops(&self) -> &[(f32, Color)] {
        &self.stops
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GradientStop, Size};

    #[test]
    fn diagonal_on_a_non_square_leaf_resolves_pixel_and_percent_stops_in_source_space() {
        let px = |v: f64| Size::Pixels(v.into());
        let pct = |v: f64| Size::Percent(v.into());
        let mut paint = LinearGradient {
            start: (pct(25.), px(5.)),
            end: (px(110.), px(85.)),
            stops: vec![
                GradientStop::get(Color::RED, px(25.)),
                GradientStop::get(Color::BLUE, pct(25.)),
                GradientStop::get(Color::WHITE, pct(100.)),
            ],
        };
        let g = SectionLinearGradient::resolve(&paint, (200., 100.)).unwrap();
        let distance =
            |x: f32, y: f32| (x - g.origin[0]) * g.axis[0] + (y - g.origin[1]) * g.axis[1];
        assert!(distance(-0.5, -0.9).abs() < 1e-5);
        assert!((distance(0.1, 0.7) - 100.).abs() < 1e-5);
        assert_eq!(
            g.stops.iter().map(|s| s.0).collect::<Vec<_>>(),
            [25., 25., 100.]
        );
        paint.stops[1].position = px(15.);
        assert!(SectionLinearGradient::resolve(&paint, (200., 100.)).is_none());
        paint.stops[1].position = px(25.);
        paint.stops[2].color = Color::TRANSPARENT;
        assert!(SectionLinearGradient::resolve(&paint, (200., 100.)).is_none());
        paint.stops[2].color = Color::WHITE;
        paint.end = paint.start.clone();
        assert!(SectionLinearGradient::resolve(&paint, (200., 100.)).is_none());
    }
}
