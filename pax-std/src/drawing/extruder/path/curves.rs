use super::CapPoint;
use kurbo::Rect;
use lyon_tessellation::{
    geometry_builder::FillVertexConstructor,
    path::{
        geom::{CubicBezierSegment, QuadraticBezierSegment},
        EndpointId, IdEvent, Path,
    },
    FillVertex, VertexSource,
};
use std::collections::HashMap;

pub(super) struct WallCurves {
    curves: HashMap<(EndpointId, EndpointId), CubicBezierSegment<f32>>,
    sources: Vec<VertexSource>,
}

impl WallCurves {
    pub(super) fn new(path: &Path) -> Self {
        let curves: HashMap<_, _> = path
            .id_iter()
            .filter_map(|event| {
                let (from, to, curve) = match event {
                    IdEvent::Quadratic { from, ctrl, to } => (
                        from,
                        to,
                        QuadraticBezierSegment {
                            from: path[from],
                            ctrl: path[ctrl],
                            to: path[to],
                        }
                        .to_cubic(),
                    ),
                    IdEvent::Cubic {
                        from,
                        ctrl1,
                        ctrl2,
                        to,
                    } => (
                        from,
                        to,
                        CubicBezierSegment {
                            from: path[from],
                            ctrl1: path[ctrl1],
                            ctrl2: path[ctrl2],
                            to: path[to],
                        },
                    ),
                    _ => return None,
                };
                Some(((from, to), curve))
            })
            .collect();
        Self {
            curves,
            sources: Vec::new(),
        }
    }

    // A generated wall edge can run in either direction along its source curve,
    // including around a hole. Use that curve's tangent on each end. Straight
    // edges and cusp points keep their geometric face normal.
    pub(super) fn normals(
        &self,
        vertices: [&CapPoint; 2],
        bounds: Rect,
        face: [f32; 3],
    ) -> [[f32; 3]; 2] {
        let ends = vertices.map(|v| &self.sources[v.sources.clone()]);
        for src in ends.iter().flat_map(|end| end.iter()) {
            let VertexSource::Edge { from, to, t } = *src else {
                continue;
            };
            let Some(curve) = self.curves.get(&(from, to)) else {
                continue;
            };
            let parameter = |vertex: &CapPoint| {
                // Lyon coalesces coincident endpoints, including the explicit
                // return to a contour's start. Either endpoint ID may survive.
                let p = vertex.position;
                if p == curve.from && (p != curve.to || t < 0.5) {
                    return Some(0.);
                }
                if p == curve.to {
                    return Some(1.);
                }
                self.sources[vertex.sources.clone()]
                    .iter()
                    .find_map(|&src| match src {
                        VertexSource::Endpoint { id } if id == from => Some(0.),
                        VertexSource::Endpoint { id } if id == to => Some(1.),
                        VertexSource::Edge { from: a, to: b, t } if (a, b) == (from, to) => Some(t),
                        _ => None,
                    })
            };
            if let [Some(a), Some(b)] = vertices.map(parameter) {
                let direction = f64::from((b - a).signum());
                return [a, b].map(|t| {
                    let tangent = curve.derivative(t).to_f64();
                    let x = direction * tangent.y / bounds.height();
                    let y = -direction * tangent.x / bounds.width();
                    let length = x.hypot(y);
                    if length > 0. && length.is_finite() {
                        [(x / length) as f32, (y / length) as f32, 0.]
                    } else {
                        face
                    }
                });
            }
        }
        [face; 2]
    }
}

impl FillVertexConstructor<CapPoint> for &mut WallCurves {
    fn new_vertex(&mut self, vertex: FillVertex) -> CapPoint {
        let start = self.sources.len();
        if !self.curves.is_empty() {
            self.sources.extend(vertex.sources());
        }
        CapPoint {
            position: vertex.position(),
            sources: start..self.sources.len(),
        }
    }
}
