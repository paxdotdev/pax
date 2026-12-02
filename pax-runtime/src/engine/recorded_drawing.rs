//! Tile-independent drawing programs. These contain values, never reactive Properties or
//! component callbacks. Surface replay executes a program without revisiting the component tree.

use super::pax_gpu_render_context::{
    convert_kurbo_to_lyon_path, to_pax_gpu_alpha_fill, to_pax_gpu_fill,
};
use kurbo::Rect;
use pax_gpu::{
    point, Box2D, DrawRange, Image, Material, Path, Stroke, StrokeCap, StrokeJoin, Transform2D,
    WgpuRenderer,
};
use pax_runtime_api::{AlphaMaskPaint, OpacityScope, Paint, PathSmoothing};
use std::{
    cell::Cell,
    collections::HashMap,
    rc::{Rc, Weak},
};

pub(super) enum Command {
    #[cfg(feature = "3d")]
    Coverage(u32, pax_runtime_api::visibility::CoverageContext),
    #[cfg(feature = "3d")]
    Solid(pax_runtime_api::mesh3::OpaqueMeshDraw),
    Begin(u32, Rc<Cell<i32>>, u32),
    End(u32),
    Save,
    Restore,
    Transform(Transform2D),
    Project(pax_runtime_api::math::ProjectedPlane),
    Clip(Path),
    Alpha(Vec<AlphaMaskPaint>, f32),
    BeginSource(Transform2D, f32),
    EndSource,
    Opacity(u32, Vec<OpacityScope>),
    #[cfg(feature = "3d")]
    Depth(u32, Option<pax_runtime_api::DepthPlane>),
    #[cfg(feature = "3d")]
    LightingSurface(u32, Option<pax_runtime_api::LightingSurface>),
    LocalPaint(Rc<LocalPaint>),
    Fill {
        path: Path,
        bounds: Rect,
        paint: Paint,
        material: Material,
        opacity: f32,
        smoothing: PathSmoothing,
    },
    Stroke {
        path: Path,
        bounds: Rect,
        paint: Paint,
        material: Material,
        opacity: f32,
        width: f32,
        cap: StrokeCap,
        join: StrokeJoin,
        range: DrawRange,
        smoothing: PathSmoothing,
    },
    Image(String, Rect, f32),
}

impl Command {
    pub(super) fn execute(
        &self,
        gpu: &mut WgpuRenderer,
        images: &HashMap<String, Image>,
        versions: &HashMap<String, u64>,
    ) {
        match self {
            #[cfg(feature = "3d")]
            Self::Coverage(id, context) => gpu.set_node_coverage_context(*id, context.clone()),
            #[cfg(feature = "3d")]
            Self::Solid(draw) => gpu.draw_convex_mesh(
                draw,
                match &draw.paint {
                    pax_runtime_api::mesh3::OpaqueMeshPaint::Solid(color) => {
                        super::pax_gpu_render_context::to_pax_gpu_color(color)
                    }
                    pax_runtime_api::mesh3::OpaqueMeshPaint::LinearGradient(_) => {
                        pax_gpu::Color::rgba(1., 1., 1., 1.)
                    }
                },
                super::pax_gpu_render_context::to_pax_gpu_material(&draw.material),
            ),
            Self::Begin(id, z, lights) => {
                gpu.begin_node(*id, z.get(), *lights);
            }
            Self::End(id) => {
                gpu.end_node(*id);
            }
            Self::Save => gpu.save(),
            Self::Restore => gpu.restore(),
            Self::Transform(t) => gpu.transform(*t),
            Self::Project(plane) => gpu.project(*plane),
            Self::Clip(p) => gpu.clip(p.clone()),
            Self::Alpha(paints, feather) => gpu.clip_alpha(
                paints
                    .iter()
                    .map(|p| {
                        let transform =
                            Transform2D::from_array(p.transform.as_coeffs().map(|v| v as f32));
                        pax_gpu::AlphaMaskPaint {
                            path: convert_kurbo_to_lyon_path(&p.path),
                            fill: to_pax_gpu_alpha_fill(
                                &p.fill,
                                p.paint_bounds,
                                transform.then(&gpu.paint_transform()),
                            ),
                            transform,
                            opacity: p.opacity.clamp(0.0, 1.0) as f32,
                            composition: p.composition,
                        }
                    })
                    .collect(),
                *feather,
            ),
            Self::BeginSource(t, feather) => gpu.begin_alpha_source(*t, *feather),
            Self::EndSource => gpu.end_alpha_source(),
            Self::Opacity(id, scopes) => gpu.set_node_opacity_scopes(*id, scopes),
            #[cfg(feature = "3d")]
            Self::Depth(id, plane) => gpu.set_node_depth_plane(*id, *plane),
            #[cfg(feature = "3d")]
            Self::LightingSurface(id, surface) => gpu.set_node_lighting_surface(*id, *surface),
            Self::LocalPaint(paint) => {
                let draw = |gpu: &mut WgpuRenderer| {
                    for command in &paint.commands {
                        command.execute(gpu, images, versions);
                    }
                };
                match paint.commands.as_slice() {
                    [Self::Fill {
                        paint: Paint::Solid(_),
                        ..
                    }
                    | Self::Stroke {
                        paint: Paint::Solid(_),
                        ..
                    }] => gpu.draw_local_paint(paint.revision, paint.opacity, draw),
                    _ => draw(gpu),
                }
            }
            Self::Fill {
                path,
                bounds,
                paint,
                material,
                opacity,
                smoothing,
            } => {
                let fill = to_pax_gpu_fill(paint, *bounds, gpu.paint_transform());
                gpu.fill_path_with_material_and_opacity_and_smoothing(
                    path.clone(),
                    fill,
                    *material,
                    *opacity,
                    *smoothing,
                );
            }
            Self::Stroke {
                path,
                bounds,
                paint,
                material,
                opacity,
                width,
                cap,
                join,
                range,
                smoothing,
            } => {
                let stroke = Stroke {
                    fill: to_pax_gpu_fill(paint, *bounds, gpu.paint_transform()),
                    weight: *width,
                    cap: *cap,
                    join: *join,
                };
                gpu.stroke_path_with_draw_range_and_material_and_opacity_and_smoothing(
                    path.clone(),
                    stroke,
                    *material,
                    *opacity,
                    *range,
                    *smoothing,
                );
            }
            Self::Image(key, rect, opacity) => {
                let _image = super::preparation_diagnostics::Span::new(
                    super::preparation_diagnostics::Stage::ImageReplay,
                );
                if let Some(image) = images.get(key) {
                    gpu.draw_image_with_opacity(
                        key,
                        *versions.get(key).unwrap_or(&0),
                        image,
                        Box2D {
                            min: point(rect.x0 as f32, rect.y0 as f32),
                            max: point(rect.x1 as f32, rect.y1 as f32),
                        },
                        *opacity,
                    );
                }
            }
        }
    }

    // Weighted payload units bound both record count and large paths/paint fields. Prefixes
    // share Rc commands but are charged per record, conservatively, rather than undercounted.
    fn units(&self) -> usize {
        1 + match self {
            Self::Fill { path, paint, .. } | Self::Stroke { path, paint, .. } => {
                path.iter().count() + paint_units(paint)
            }
            Self::LocalPaint(paint) => paint.units,
            Self::Clip(path) => path.iter().count(),
            Self::Alpha(paints, _) => paints
                .iter()
                .map(|p| p.path.elements().len() + paint_units(&p.fill) + 1)
                .sum(),
            Self::Opacity(_, scopes) => scopes.len(),
            Self::Image(key, ..) => key.len(),
            _ => 0,
        }
    }
}

fn paint_units(paint: &Paint) -> usize {
    1 + match paint {
        Paint::Solid(_) => 0,
        Paint::LinearGradient(p) => p.stops.len(),
        Paint::RadialGradient(p) => p.stops.len(),
        Paint::MeshGradient(p) => p.rows.iter().map(Vec::len).sum(),
        Paint::Blend(paints) => paints.iter().map(|(p, _)| paint_units(p)).sum(),
    }
}

pub(super) struct LocalPaint {
    pub node_id: u32,
    pub revision: u64,
    pub opacity: f64,
    pub commands: Vec<Command>,
    units: usize,
}

impl LocalPaint {
    pub fn new(node_id: u32, revision: u64, opacity: f64) -> Self {
        Self {
            node_id,
            revision,
            opacity,
            commands: Vec::new(),
            units: 0,
        }
    }

    pub fn push(&mut self, command: Command) {
        debug_assert!(matches!(
            command,
            Command::Fill { .. } | Command::Stroke { .. }
        ));
        self.units += command.units();
        self.commands.push(command);
    }
}

pub(super) struct Drawing {
    pub bounds: Rect,
    pub commands: Vec<Rc<Command>>,
    units: usize,
}

struct Pending {
    id: u32,
    bounds: Option<Rect>,
    start: usize,
    save_depth: usize,
    commands: Vec<Rc<Command>>,
}

#[derive(Default)]
struct Recording {
    state: Vec<Rc<Command>>,
    saves: Vec<usize>,
    pending: Vec<Pending>,
    source_depth: usize,
}

#[derive(Default)]
pub(super) struct DrawingCache {
    recordings: HashMap<usize, Recording>,
    drawings: HashMap<(usize, u32), (Rc<Drawing>, u64)>,
    // Commands, including shared ancestor prefixes and in-flight replay records,
    // own the order cells. Weak lookup entries do not extend drawing lifetimes.
    orders: HashMap<(usize, u32), Weak<Cell<i32>>>,
    clock: u64,
    units: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
}

impl DrawingCache {
    const MAX_UNITS: usize = 1_000_000;
    const MAX_RECORDS: usize = 4096;

    pub fn begin(&mut self, layer: usize, id: u32, z: i32, lights: u32, bounds: Option<Rect>) {
        let order = self
            .orders
            .get(&(layer, id))
            .and_then(Weak::upgrade)
            .unwrap_or_else(|| Rc::new(Cell::new(z)));
        order.set(z);
        self.orders.insert((layer, id), Rc::downgrade(&order));
        self.remove(layer, id);
        let r = self.recordings.entry(layer).or_default();
        r.pending.push(Pending {
            id,
            bounds: bounds.filter(|_| r.source_depth == 0),
            start: r.state.len(),
            save_depth: r.saves.len(),
            commands: r.state.clone(),
        });
        self.push(layer, Rc::new(Command::Begin(id, order, lights)));
    }

    pub fn local_paint(&self, layer: usize, id: u32) -> Option<Rc<LocalPaint>> {
        let (drawing, _) = self.drawings.get(&(layer, id))?;
        drawing
            .commands
            .iter()
            .rev()
            .find_map(|cmd| match cmd.as_ref() {
                Command::LocalPaint(paint) if paint.node_id == id => Some(paint.clone()),
                _ => None,
            })
    }

    pub fn update_orders(&mut self, layer: usize, orders: &[(u32, i32)]) {
        for &(id, z) in orders {
            if let Some(order) = self.orders.get(&(layer, id)).and_then(Weak::upgrade) {
                order.set(z);
            }
        }
    }

    pub fn push(&mut self, layer: usize, command: Rc<Command>) {
        let r = self.recordings.entry(layer).or_default();
        for pending in &mut r.pending {
            pending.commands.push(Rc::clone(&command));
        }
        match command.as_ref() {
            Command::Save => {
                // Frame/Mask begin a node before saving the clip state. Restoring that state
                // must also discard its bookkeeping Begin, not leave it in a leaf's prefix.
                let checkpoint = r
                    .pending
                    .last()
                    .filter(|p| r.state.len() == p.start + 1)
                    .map_or(r.state.len(), |p| p.start);
                r.saves.push(checkpoint);
            }
            Command::Restore => {
                if let Some(checkpoint) = r.saves.pop() {
                    r.state.truncate(checkpoint);
                }
                return;
            }
            Command::BeginSource(..) => r.source_depth += 1,
            Command::EndSource => r.source_depth = r.source_depth.saturating_sub(1),
            _ => {}
        }
        r.state.push(command);
    }

    pub fn end(&mut self, layer: usize, id: u32) {
        self.push(layer, Rc::new(Command::End(id)));
        let r = self.recordings.get_mut(&layer).unwrap();
        let Some(pending) = r.pending.pop() else {
            return;
        };
        assert_eq!(pending.id, id, "unbalanced logical drawing node");
        if r.saves.len() == pending.save_depth {
            r.state.truncate(pending.start);
        } else {
            // A clip owner persists after end_node. Preserve its complete program, including
            // detached source draws whose own save/restore pairs have already unwound.
            r.state = pending.commands.clone();
        }
        if let Some(bounds) = pending.bounds {
            let units = pending.commands.iter().map(|c| c.units()).sum();
            if units <= Self::MAX_UNITS {
                self.clock += 1;
                self.units += units;
                self.drawings.insert(
                    (layer, id),
                    (
                        Rc::new(Drawing {
                            bounds,
                            commands: pending.commands,
                            units,
                        }),
                        self.clock,
                    ),
                );
                self.evict();
            }
        }
    }

    fn evict(&mut self) {
        while self.units > Self::MAX_UNITS || self.drawings.len() > Self::MAX_RECORDS {
            let Some((&key, _)) = self.drawings.iter().min_by_key(|(_, (_, used))| used) else {
                break;
            };
            self.remove(key.0, key.1);
            self.evictions += 1;
        }
    }

    pub fn get(&mut self, layer: usize, id: u32) -> Option<Rc<Drawing>> {
        self.clock += 1;
        if let Some((drawing, used)) = self.drawings.get_mut(&(layer, id)) {
            *used = self.clock;
            self.hits += 1;
            Some(Rc::clone(drawing))
        } else {
            self.misses += 1;
            None
        }
    }

    pub fn remove(&mut self, layer: usize, id: u32) {
        if let Some((drawing, _)) = self.drawings.remove(&(layer, id)) {
            self.units -= drawing.units;
        }
    }

    pub fn finish_frame(&mut self, layer: usize) {
        self.recordings.remove(&layer);
        self.orders.retain(|_, order| order.strong_count() > 0);
    }

    pub fn truncate_layers(&mut self, count: usize) {
        self.drawings.retain(|(layer, _), _| *layer < count);
        self.units = self.drawings.values().map(|(d, _)| d.units).sum();
        self.recordings.retain(|layer, _| *layer < count);
        self.orders.retain(|(layer, _), _| *layer < count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_updates_reach_shared_prefixes_and_evicted_in_flight_drawings() {
        let mut cache = DrawingCache::default();
        cache.begin(0, 1, 1, 0, None);
        cache.push(0, Rc::new(Command::Save));
        leaf(&mut cache, 2);
        let in_flight = cache.get(0, 2).unwrap();
        cache.remove(0, 2);
        cache.finish_frame(0);
        cache.update_orders(0, &[(1, 10), (2, 20)]);
        let orders: Vec<_> = in_flight
            .commands
            .iter()
            .filter_map(|c| match c.as_ref() {
                Command::Begin(id, z, _) => Some((*id, z.get())),
                _ => None,
            })
            .collect();
        assert_eq!(orders, vec![(1, 10), (2, 20)]);
        drop(in_flight);
        cache.finish_frame(0);
        assert!(cache.orders.is_empty());
    }

    fn leaf(cache: &mut DrawingCache, id: u32) {
        cache.begin(0, id, 0, 0, Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
        cache.push(0, Rc::new(Command::Save));
        cache.push(0, Rc::new(Command::Image("test".into(), Rect::ZERO, 1.0)));
        cache.push(0, Rc::new(Command::Restore));
        cache.end(0, id);
    }

    #[test]
    fn nested_drawings_replay_only_their_own_paint_program() {
        let mut cache = DrawingCache::default();
        let bounds = Some(Rect::new(0., 0., 10., 10.));
        let parent = Rc::new(LocalPaint::new(1, 7, 1.));
        let child = Rc::new(LocalPaint::new(2, 7, 1.));
        cache.begin(0, 1, 0, 0, bounds);
        cache.push(0, Rc::new(Command::LocalPaint(parent.clone())));
        cache.begin(0, 2, 0, 0, bounds);
        cache.push(0, Rc::new(Command::LocalPaint(child.clone())));
        cache.end(0, 2);
        cache.end(0, 1);
        assert!(Rc::ptr_eq(&cache.local_paint(0, 1).unwrap(), &parent));
        assert!(Rc::ptr_eq(&cache.local_paint(0, 2).unwrap(), &child));
    }

    #[test]
    fn cached_leaf_keeps_ancestor_clip_but_not_previous_sibling() {
        let mut cache = DrawingCache::default();
        cache.begin(0, 10, 0, 0, None);
        cache.push(0, Rc::new(Command::Save));
        cache.push(0, Rc::new(Command::Clip(Path::builder().build())));
        cache.end(0, 10);
        leaf(&mut cache, 11);
        leaf(&mut cache, 12);
        let drawing = cache.get(0, 12).unwrap();
        let ids: Vec<_> = drawing
            .commands
            .iter()
            .filter_map(|c| match c.as_ref() {
                Command::Begin(id, ..) => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, [10, 12]);
        cache.push(0, Rc::new(Command::Restore));
        leaf(&mut cache, 13);
        assert!(matches!(
            cache.get(0, 13).unwrap().commands[0].as_ref(),
            Command::Begin(13, ..)
        ));
        cache.finish_frame(0);
        assert!(
            cache.get(0, 12).is_some(),
            "surface turnover must not evict the drawing"
        );
    }

    #[test]
    fn detached_mask_source_is_preserved_as_part_of_clip_prefix() {
        let mut cache = DrawingCache::default();
        cache.begin(0, 10, 0, 0, None);
        cache.push(0, Rc::new(Command::Save));
        cache.push(
            0,
            Rc::new(Command::BeginSource(Transform2D::identity(), 0.0)),
        );
        leaf(&mut cache, 20);
        cache.push(0, Rc::new(Command::EndSource));
        cache.end(0, 10);
        leaf(&mut cache, 11);
        leaf(&mut cache, 12);
        cache.push(0, Rc::new(Command::Restore));
        cache.finish_frame(0);
        let drawing = cache.get(0, 12).unwrap();
        let ids: Vec<_> = drawing
            .commands
            .iter()
            .filter_map(|c| match c.as_ref() {
                Command::Begin(id, ..) => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(ids, [10, 20, 12]);
        assert!(
            cache.get(0, 11).is_some(),
            "both batched leaves retain independent drawings"
        );
        assert!(
            cache.get(0, 20).is_none(),
            "source cannot replay without its owner"
        );
    }

    #[test]
    fn cache_is_bounded_and_removal_and_layer_reuse_drop_old_drawings() {
        let mut cache = DrawingCache::default();
        for id in 0..DrawingCache::MAX_RECORDS as u32 + 2 {
            leaf(&mut cache, id);
        }
        assert_eq!(cache.drawings.len(), DrawingCache::MAX_RECORDS);
        assert!(cache.get(0, 0).is_none());
        cache.remove(0, 10);
        assert!(cache.get(0, 10).is_none());
        cache.truncate_layers(0);
        assert_eq!(cache.units, 0);
        assert!(cache.drawings.is_empty());
    }
}
