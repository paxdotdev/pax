//! Retained CPU contours for paths that resolve to the same local painted shape.
use kurbo::{BezPath, PathEl, Point};
use pax_runtime_api::{Fill, Size, Stroke, StrokeCap, StrokeJoin};
use std::{
    collections::{HashMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    mem::size_of,
    rc::Rc,
};

/// Paint inputs that change the union of a fill and its expanded stroke contours.
#[derive(PartialEq)]
pub struct AppearanceCoverageShape {
    filled: bool,
    strokes: Vec<(f64, StrokeCap, StrokeJoin)>,
}

impl AppearanceCoverageShape {
    /// Captures the active fill and ordered, visible stroke geometry in the current property graph.
    pub fn new(fills: &[Fill], strokes: &[Stroke]) -> Self {
        Self {
            filled: fills.iter().any(|fill| {
                fill.paint.local().get().coverage_alpha_0_1()
                    * fill.opacity.local().get().to_float_0_1()
                    > f64::EPSILON
            }),
            strokes: strokes
                .iter()
                .filter_map(|stroke| {
                    let width = match stroke.width.local().get() {
                        Size::Pixels(value) if value.to_float().is_finite() => {
                            value.to_float().max(0.0)
                        }
                        _ => 0.0,
                    };
                    (width > f64::EPSILON
                        && stroke.paint.local().get().coverage_alpha_0_1()
                            * stroke.opacity.local().get().to_float_0_1()
                            > f64::EPSILON)
                        .then(|| (width, stroke.cap.local().get(), stroke.join.local().get()))
                })
                .collect(),
        }
    }

    /// Builds exact local coverage without consulting retained geometry.
    pub fn outline(&self, path: &BezPath) -> BezPath {
        let mut coverage = if self.filled {
            path.clone()
        } else {
            BezPath::new()
        };
        for (width, cap, join) in &self.strokes {
            if let Some(stroke) = pax_runtime_api::drawing::stroke_utils::stroked_outline_with_style(
                path, *width, cap, join,
            ) {
                coverage.extend(stroke);
            }
        }
        coverage
    }
}

// Charge retained path and stroke allocations. The separate entry limit also bounds
// hash table, shared-pointer and FIFO bookkeeping for small shapes.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;

struct Entry {
    path: BezPath,
    style: AppearanceCoverageShape,
    outline: Option<Rc<BezPath>>,
    bytes: usize,
}

#[derive(Default)]
pub(crate) struct LocalOutlines {
    entries: HashMap<u64, Entry>,
    order: VecDeque<u64>,
    bytes: usize,
}

// kurbo keeps its Vec capacity private. Moving the elements through its owning
// iterator exposes the actual allocation size, including spare capacity.
fn accounted(path: BezPath) -> (BezPath, usize) {
    let elements: Vec<_> = path.into_iter().collect();
    let bytes = elements.capacity() * size_of::<PathEl>();
    (BezPath::from_vec(elements), bytes)
}

fn signature(path: &BezPath, style: &AppearanceCoverageShape) -> u64 {
    let mut hash = DefaultHasher::new();
    fn point(p: Point, h: &mut DefaultHasher) {
        for v in [p.x, p.y] {
            (if v == 0.0 { 0 } else { v.to_bits() }).hash(h);
        }
    }
    for el in path.elements() {
        std::mem::discriminant(el).hash(&mut hash);
        match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => point(p, &mut hash),
            PathEl::QuadTo(a, b) => {
                point(a, &mut hash);
                point(b, &mut hash);
            }
            PathEl::CurveTo(a, b, c) => {
                point(a, &mut hash);
                point(b, &mut hash);
                point(c, &mut hash);
            }
            PathEl::ClosePath => {}
        }
    }
    style.filled.hash(&mut hash);
    for (width, cap, join) in &style.strokes {
        width.to_bits().hash(&mut hash);
        cap.hash(&mut hash);
        join.hash(&mut hash);
    }
    hash.finish()
}

impl LocalOutlines {
    pub(crate) fn resolve<T>(
        &mut self,
        path: BezPath,
        style: AppearanceCoverageShape,
        on_build: impl FnOnce() -> T,
    ) -> Option<Rc<BezPath>> {
        if style.strokes.is_empty() {
            return (style.filled && !path.elements().is_empty()).then(|| Rc::new(path));
        }
        let key = signature(&path, &style);
        if let Some(entry) = self.entries.get(&key) {
            if entry.style == style && entry.path == path {
                return entry.outline.clone();
            }
        }
        let _build = on_build();
        let (outline, outline_bytes) = accounted(style.outline(&path));
        let outline = (!outline.elements().is_empty()).then(|| Rc::new(outline));
        let (path, path_bytes) = accounted(path);
        let bytes = path_bytes
            + outline_bytes
            + style.strokes.capacity() * size_of::<(f64, StrokeCap, StrokeJoin)>()
            + size_of::<Entry>()
            + 2 * size_of::<u64>();
        // On a hash collision the existing contour stays resident. The caller
        // still receives the exact result it just built.
        if bytes <= MAX_BYTES && !self.entries.contains_key(&key) {
            while self.bytes + bytes > MAX_BYTES || self.entries.len() >= MAX_ENTRIES {
                let oldest = self.order.pop_front().unwrap();
                self.bytes -= self.entries.remove(&oldest).unwrap().bytes;
            }
            self.bytes += bytes;
            self.order.push_back(key);
            self.entries.insert(
                key,
                Entry {
                    path,
                    style,
                    outline: outline.clone(),
                    bytes,
                },
            );
        }
        outline
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn shape(x: f64) -> BezPath {
        let mut p = BezPath::new();
        p.move_to((0., 0.));
        p.quad_to((x, 10.), (12., 5.));
        p
    }

    fn style() -> AppearanceCoverageShape {
        AppearanceCoverageShape {
            filled: true,
            strokes: vec![(2., StrokeCap::Round, StrokeJoin::Miter)],
        }
    }

    #[test]
    fn collision_never_substitutes_an_unrelated_contour() {
        let mut cache = LocalOutlines::default();
        let original = cache.resolve(shape(1.), style(), || ()).unwrap();
        let mut wrong = cache
            .entries
            .remove(&signature(&shape(1.), &style()))
            .unwrap();
        wrong.path = shape(3.);
        cache.entries.insert(signature(&shape(2.), &style()), wrong);
        let new = cache.resolve(shape(2.), style(), || ()).unwrap();
        assert_ne!(original, new);
        assert_eq!(*new, style().outline(&shape(2.)));
    }

    #[test]
    fn unique_shapes_remain_bounded_and_eviction_preserves_live_nodes() {
        let mut cache = LocalOutlines::default();
        let old = cache.resolve(shape(0.), style(), || ()).unwrap();
        let builds = Cell::new(0);
        for i in 1..500 {
            let path = shape(i as f64);
            let shared = cache
                .resolve(path.clone(), style(), || builds.set(builds.get() + 1))
                .unwrap();
            assert_eq!(*shared, style().outline(&path));
            assert!(cache.bytes <= MAX_BYTES && cache.entries.len() <= MAX_ENTRIES);
            assert_eq!(cache.entries.len(), cache.order.len());
        }
        assert_eq!(builds.get(), 499);
        let fresh = cache
            .resolve(shape(-0.), style(), || builds.set(builds.get() + 1))
            .unwrap();
        assert_eq!(old, fresh);
        assert_eq!(builds.get(), 500);
        assert!(Rc::ptr_eq(
            &fresh,
            &cache
                .resolve(shape(0.), style(), || panic!("expected hit"))
                .unwrap()
        ));
    }

    #[test]
    fn overlapping_strokes_keep_their_order_and_collapsed_caps_remain_distinct() {
        let mut cache = LocalOutlines::default();
        let mut p = BezPath::new();
        p.move_to((2., 3.));
        p.line_to((2., 3.));
        let mut styles = vec![
            (4., StrokeCap::Round, StrokeJoin::Round),
            (8., StrokeCap::Square, StrokeJoin::Bevel),
        ];
        for _ in 0..2 {
            let style = AppearanceCoverageShape {
                filled: false,
                strokes: styles.clone(),
            };
            let result = cache.resolve(p.clone(), style, || ()).unwrap();
            let mut reference = BezPath::new();
            for (width, cap, join) in &styles {
                let stroke = pax_runtime_api::ResolvedStroke {
                    width: Size::Pixels((*width).into()),
                    cap: cap.clone(),
                    join: join.clone(),
                    paint: Default::default(),
                    material: pax_runtime_api::ResolvedMaterial::Unlit,
                    opacity: Default::default(),
                };
                reference.extend(
                    pax_runtime_api::drawing::stroke_utils::stroked_outline_path(&p, &stroke)
                        .unwrap(),
                );
            }
            assert_eq!(*result, reference);
            styles.reverse();
        }
        let butt = AppearanceCoverageShape {
            filled: false,
            strokes: vec![(4., StrokeCap::Butt, StrokeJoin::Round)],
        };
        assert!(cache.resolve(p, butt, || ()).is_none());
        assert_eq!(cache.entries.len(), 3);
    }

    #[test]
    fn oversized_contours_bypass_the_cache() {
        let mut cache = LocalOutlines::default();
        let mut p = BezPath::new();
        p.move_to((0., 0.));
        for i in 0..MAX_BYTES / size_of::<PathEl>() {
            p.line_to((i as f64, 0.));
        }
        assert!(cache.resolve(p, style(), || ()).is_some());
        assert!(cache.entries.is_empty() && cache.bytes == 0);
    }
}
