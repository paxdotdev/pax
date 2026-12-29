mod capture_scene;
#[cfg(feature = "shaders")]
mod effects;
#[cfg(feature = "shaders")]
use effects::{EffectCapture, EffectNode, EffectRecording};
mod lighting;
mod opacity;
#[cfg(feature = "3d")]
mod opaque_depth;
#[cfg(feature = "3d")]
mod solid;
mod source_capture;
#[cfg(feature = "3d")]
mod spatial;
#[cfg(feature = "3d")]
mod spatial_fade;
use crate::render_backend::stencil;
use crate::render_backend::CpuBuffers;
use crate::render_backend::RetainedImageDraw;
use crate::render_backend::RetainedVectorResource;
use crate::render_backend::SharedRetainedVectorResource;
use crate::render_backend::MAX_BATCH_COLORS;
use crate::render_backend::MAX_BATCH_GRADIENTS;
use crate::render_backend::MAX_BATCH_MATERIALS;
use crate::render_backend::MAX_BATCH_PRIMITIVES;
use crate::render_backend::MAX_BATCH_TRANSFORMS;
use crate::render_backend::{RetainedBatchRun, RetainedBatchSegment, RetainedDraw};
use crate::Box2D;
use crate::Image;
use crate::Point2D;
use crate::Transform2D;
use crate::Vector2D;
use lighting::LightingDependencies;
use lyon::geom::{CubicBezierSegment, QuadraticBezierSegment, Segment};
use lyon::lyon_tessellation::BuffersBuilder;
use lyon::lyon_tessellation::FillOptions;
use lyon::lyon_tessellation::FillRule;
use lyon::lyon_tessellation::FillTessellator;
use lyon::lyon_tessellation::FillVertex;
use lyon::lyon_tessellation::VertexBuffers;
use lyon::math::Point as LyonPoint;
use lyon::path::EndpointId;
use lyon::path::Path;
use lyon::path::PathEvent;
use lyon::tessellation::StrokeOptions;
use lyon::tessellation::StrokeTessellator;
use lyon::tessellation::StrokeVertex;
use lyon::tessellation::VertexSource;
use opacity::collect_opacity_group_keys;
use pax_runtime_api::{OpacityScope, PathSmoothing};
#[cfg(feature = "3d")]
use solid::RetainedSolid;
use source_capture::{SourceCapture, SourceRecording};

use crate::point;
use crate::render_backend::data::GpuColor;
use crate::render_backend::data::GpuGradient;
use crate::render_backend::data::GpuMaterial;
use crate::render_backend::data::GpuPrimitive;
use crate::render_backend::data::GpuSceneLight;
use crate::render_backend::data::GpuSceneLighting;
use crate::render_backend::data::GpuTransform;
use crate::render_backend::data::GpuVertex;
use crate::render_backend::data::MAX_SCENE_LIGHTS;
use crate::render_backend::CachedTextureResource;
use crate::render_backend::CapturedFrame;
use crate::render_backend::PrimitiveBatch;
use crate::render_backend::PrimitiveBatchSegment;
use crate::render_backend::RenderBackend;
use crate::render_backend::ScissorRect;
use crate::render_backend::VectorResourceDirty;
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

const DEFAULT_TESSELLATION_TOLERANCE: f32 = 0.1;

/// Vector paint used to construct a surface-local alpha mask.
pub struct AlphaMaskPaint {
    pub path: Path,
    pub transform: Transform2D,
    pub fill: Fill,
    pub opacity: f32,
    pub composition: Option<(u32, f32)>,
}
const MAX_VECTOR_GEOMETRY_CACHE_BYTES: usize = 16 * 1024 * 1024;
const MAX_VECTOR_RESOURCE_CACHE_BYTES: usize = 128 * 1024 * 1024;
pub const NATIVE_VECTOR_RESOURCE_CACHE_BYTES: usize = 256 * 1024 * 1024;

type SharedVectorGeometryCache = Rc<RefCell<VectorGeometryCache>>;
type SharedVectorResourceCache = Rc<RefCell<VectorResourceCache>>;

/// Point-in-time cache accounting for explicit renderer diagnostics.
///
/// Bytes use each cache's existing budget charge, not process RSS or driver residency.
/// Resource ownership describes Rust `Rc` owners outside the cache; it does not count
/// references retained internally by wgpu or in-flight GPU work. Sibling surface tiles
/// share these caches, so snapshots with the same cache identity must not be summed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VectorCacheMemorySnapshot {
    /// Opaque identities valid only during this process and these caches' lifetimes.
    pub geometry_cache_id: usize,
    pub resource_cache_id: usize,
    pub geometry_entries: usize,
    pub geometry_bytes: usize,
    pub geometry_max_bytes: usize,
    pub resource_entries: usize,
    pub resource_bytes: usize,
    /// Eviction can exceed this target while entries have external Rust owners.
    pub resource_max_bytes: usize,
    pub resource_cache_only_entries: usize,
    pub resource_cache_only_bytes: usize,
    pub resource_externally_held_entries: usize,
    pub resource_externally_held_bytes: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ResourceCacheOwnership {
    cache_only_entries: usize,
    cache_only_bytes: usize,
    externally_held_entries: usize,
    externally_held_bytes: usize,
}

fn resource_cache_ownership<'a, T: 'a>(
    entries: impl Iterator<Item = (&'a Rc<T>, usize)>,
) -> ResourceCacheOwnership {
    let mut snapshot = ResourceCacheOwnership::default();
    for (resource, bytes) in entries {
        // Borrow the Rc: cloning here would misclassify cache-only resources.
        if Rc::strong_count(resource) == 1 {
            snapshot.cache_only_entries += 1;
            snapshot.cache_only_bytes = snapshot.cache_only_bytes.saturating_add(bytes);
        } else {
            snapshot.externally_held_entries += 1;
            snapshot.externally_held_bytes = snapshot.externally_held_bytes.saturating_add(bytes);
        }
    }
    snapshot
}

fn snapshot_vector_caches(
    geometry: &SharedVectorGeometryCache,
    resources: &SharedVectorResourceCache,
) -> VectorCacheMemorySnapshot {
    let geometry_cache = geometry.borrow();
    let resource_cache = resources.borrow();
    let ownership = resource_cache_ownership(
        resource_cache
            .entries
            .values()
            .map(|entry| (&entry.resource, entry.bytes)),
    );
    VectorCacheMemorySnapshot {
        geometry_cache_id: Rc::as_ptr(geometry) as usize,
        resource_cache_id: Rc::as_ptr(resources) as usize,
        geometry_entries: geometry_cache.entries.len(),
        geometry_bytes: geometry_cache.current_bytes,
        geometry_max_bytes: geometry_cache.max_bytes,
        resource_entries: resource_cache.entries.len(),
        resource_bytes: resource_cache.current_bytes,
        resource_max_bytes: resource_cache.max_bytes,
        resource_cache_only_entries: ownership.cache_only_entries,
        resource_cache_only_bytes: ownership.cache_only_bytes,
        resource_externally_held_entries: ownership.externally_held_entries,
        resource_externally_held_bytes: ownership.externally_held_bytes,
    }
}

/// Resource churn counters for renderer profiling.
/// Effect counters are available with the opt-in `shaders` Cargo feature.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceChurnStats {
    #[cfg(feature = "shaders")]
    pub effect_source_renders: u64,
    #[cfg(feature = "shaders")]
    pub effect_source_cache_hits: u64,
    #[cfg(feature = "shaders")]
    pub effect_pipeline_compilations: u64,
    #[cfg(feature = "shaders")]
    pub effect_texture_allocations: u64,
    #[cfg(feature = "shaders")]
    pub effect_texture_bytes: u64,
    #[cfg(feature = "shaders")]
    pub effect_cache_hits: u64,
    #[cfg(feature = "shaders")]
    pub effect_passes: u64,
    #[cfg(feature = "shaders")]
    pub effect_pixels: u64,

    pub mesh_texture_allocations: u64,
    /// Bytes allocated for mesh textures during this sample (not current residency).
    pub mesh_texture_bytes: u64,
    pub mesh_coefficient_upload_bytes: u64,
    pub mesh_raster_passes: u64,
    pub mesh_cache_hits: u64,
    pub mesh_topology_allocations: u64,
    #[cfg(feature = "3d")]
    pub solid_geometry_upload_bytes: u64,
    #[cfg(feature = "3d")]
    pub solid_uniform_updates: u64,
    /// Opaque planar draws resolved by hardware depth instead of CPU fragments.
    #[cfg(feature = "3d")]
    pub opaque_depth_draws: u64,
    /// Bytes uploaded for retained planar depth equations (16 per changed draw).
    #[cfg(feature = "3d")]
    pub opaque_depth_upload_bytes: u64,
    /// Solid/plane stencil plans rebuilt after geometric dependency changes.
    #[cfg(feature = "3d")]
    pub solid_clip_preparations: u64,
    /// Solid/plane stencils reused without contour conversion or tessellation.
    #[cfg(feature = "3d")]
    pub solid_clip_reuses: u64,
    /// Exact presence/absence views rendered for spatial group fades.
    #[cfg(feature = "3d")]
    pub spatial_fade_renders: u64,
    #[cfg(feature = "3d")]
    pub spatial_fade_cache_hits: u64,
    /// Components exceeding the exact spatial fade state budget.
    #[cfg(feature = "3d")]
    pub spatial_fade_overflows: u64,
    pub flushes: u64,
    pub opacity_group_renders: u64,
    pub opacity_group_cache_hits: u64,
    pub alpha_source_renders: u64,
    pub alpha_source_cache_hits: u64,
    pub retained_scene_resets: u64,
    pub vector_batch_flushes: u64,
    pub vector_buffer_rebuilds: u64,
    pub vector_geometry_rebuilds: u64,
    pub vector_geometry_cache_hits: u64,
    pub vector_geometry_cache_misses: u64,
    pub vector_geometry_cache_evictions: u64,
    pub vector_geometry_cache_bytes: u64,
    pub tessellated_vertices: u64,
    pub tessellated_indices: u64,
    pub cached_vertices_reused: u64,
    pub cached_indices_reused: u64,
    pub vector_resource_creates: u64,
    pub vector_resource_updates: u64,
    pub vector_resource_recreates: u64,
    pub vector_resource_create_bytes: u64,
    pub vector_resource_update_bytes: u64,
    pub vector_resource_cache_hits: u64,
    pub vector_resource_cache_misses: u64,
    pub vector_resource_cache_evictions: u64,
    pub vector_resource_cache_bytes: u64,
    pub texture_creates: u64,
    pub image_draw_creates: u64,
    pub texture_upload_bytes: u64,
    /// Tile-local bindings created using an already resident sibling image texture.
    pub texture_cache_hits: u64,
    pub retained_nodes_considered: u64,
    pub retained_nodes_visible: u64,
    pub retained_draw_batches: u64,
    pub retained_draws: u64,
    /// Surface fragments painted by spatial composition in this sample.
    pub spatial_fragments: u64,
    /// Fragments requiring an additional stencil clip after a plane split.
    pub spatial_clip_fragments: u64,
    /// Color passes used by the spatial fragment painter, including screenshot mirrors.
    /// Excludes frame clears, separate stencil syncs, and the group-opacity region path.
    pub spatial_paint_passes: u64,
    pub retained_vector_draws: u64,
    pub retained_image_draws: u64,
}

impl ResourceChurnStats {
    pub fn merge(&mut self, other: Self) {
        self.mesh_texture_allocations += other.mesh_texture_allocations;
        self.mesh_texture_bytes += other.mesh_texture_bytes;
        self.mesh_coefficient_upload_bytes += other.mesh_coefficient_upload_bytes;
        self.mesh_raster_passes += other.mesh_raster_passes;
        self.mesh_cache_hits += other.mesh_cache_hits;
        self.mesh_topology_allocations += other.mesh_topology_allocations;
        self.flushes += other.flushes;
        #[cfg(feature = "3d")]
        {
            self.solid_geometry_upload_bytes += other.solid_geometry_upload_bytes;
            self.solid_uniform_updates += other.solid_uniform_updates;
            self.opaque_depth_draws += other.opaque_depth_draws;
            self.opaque_depth_upload_bytes += other.opaque_depth_upload_bytes;
            self.solid_clip_preparations += other.solid_clip_preparations;
            self.solid_clip_reuses += other.solid_clip_reuses;
            self.spatial_fade_renders += other.spatial_fade_renders;
            self.spatial_fade_cache_hits += other.spatial_fade_cache_hits;
            self.spatial_fade_overflows += other.spatial_fade_overflows;
        }
        #[cfg(feature = "shaders")]
        {
            self.effect_source_renders += other.effect_source_renders;
            self.effect_source_cache_hits += other.effect_source_cache_hits;
            self.effect_pipeline_compilations += other.effect_pipeline_compilations;
            self.effect_texture_allocations += other.effect_texture_allocations;
            self.effect_texture_bytes += other.effect_texture_bytes;
            self.effect_cache_hits += other.effect_cache_hits;
            self.effect_passes += other.effect_passes;
            self.effect_pixels += other.effect_pixels;
        }
        self.opacity_group_renders += other.opacity_group_renders;
        self.opacity_group_cache_hits += other.opacity_group_cache_hits;
        self.alpha_source_renders += other.alpha_source_renders;
        self.alpha_source_cache_hits += other.alpha_source_cache_hits;
        self.retained_scene_resets += other.retained_scene_resets;
        self.vector_batch_flushes += other.vector_batch_flushes;
        self.vector_buffer_rebuilds += other.vector_buffer_rebuilds;
        self.vector_geometry_rebuilds += other.vector_geometry_rebuilds;
        self.vector_geometry_cache_hits += other.vector_geometry_cache_hits;
        self.vector_geometry_cache_misses += other.vector_geometry_cache_misses;
        self.vector_geometry_cache_evictions += other.vector_geometry_cache_evictions;
        self.vector_geometry_cache_bytes = self
            .vector_geometry_cache_bytes
            .max(other.vector_geometry_cache_bytes);
        self.tessellated_vertices += other.tessellated_vertices;
        self.tessellated_indices += other.tessellated_indices;
        self.cached_vertices_reused += other.cached_vertices_reused;
        self.cached_indices_reused += other.cached_indices_reused;
        self.vector_resource_creates += other.vector_resource_creates;
        self.vector_resource_updates += other.vector_resource_updates;
        self.vector_resource_recreates += other.vector_resource_recreates;
        self.vector_resource_create_bytes += other.vector_resource_create_bytes;
        self.vector_resource_update_bytes += other.vector_resource_update_bytes;
        self.vector_resource_cache_hits += other.vector_resource_cache_hits;
        self.vector_resource_cache_misses += other.vector_resource_cache_misses;
        self.vector_resource_cache_evictions += other.vector_resource_cache_evictions;
        self.vector_resource_cache_bytes = self
            .vector_resource_cache_bytes
            .max(other.vector_resource_cache_bytes);
        self.texture_creates += other.texture_creates;
        self.image_draw_creates += other.image_draw_creates;
        self.texture_upload_bytes += other.texture_upload_bytes;
        self.texture_cache_hits += other.texture_cache_hits;
        self.retained_nodes_considered += other.retained_nodes_considered;
        self.retained_nodes_visible += other.retained_nodes_visible;
        self.retained_draw_batches += other.retained_draw_batches;
        self.retained_draws += other.retained_draws;
        self.spatial_fragments += other.spatial_fragments;
        self.spatial_clip_fragments += other.spatial_clip_fragments;
        self.spatial_paint_passes += other.spatial_paint_passes;
        self.retained_vector_draws += other.retained_vector_draws;
        self.retained_image_draws += other.retained_image_draws;
    }

    pub fn has_resource_churn(&self) -> bool {
        let mut stats = *self;
        stats.flushes = 0;
        stats.mesh_cache_hits = 0;
        #[cfg(feature = "3d")]
        {
            stats.spatial_fade_renders = 0;
            stats.solid_clip_reuses = 0;
            stats.opaque_depth_draws = 0;
            stats.spatial_fade_cache_hits = 0;
            stats.spatial_fade_overflows = 0;
        }
        #[cfg(feature = "shaders")]
        {
            stats.effect_source_renders = 0;
            stats.effect_source_cache_hits = 0;
            stats.effect_cache_hits = 0;
            stats.effect_passes = 0;
            stats.effect_pixels = 0;
        }
        stats.opacity_group_renders = 0;
        stats.opacity_group_cache_hits = 0;
        stats.alpha_source_renders = 0;
        stats.alpha_source_cache_hits = 0;
        stats.retained_nodes_considered = 0;
        stats.retained_nodes_visible = 0;
        stats.retained_draw_batches = 0;
        stats.retained_draws = 0;
        stats.spatial_fragments = 0;
        stats.spatial_clip_fragments = 0;
        stats.spatial_paint_passes = 0;
        stats.retained_vector_draws = 0;
        stats.retained_image_draws = 0;
        stats != Self::default()
    }
}

/// Retained scene renderer that records Pax vector/image commands and flushes them through wgpu.
///
/// Transform and clip identities remain stable until their owning node releases them.
/// GPU uniform pages grow with scene demand; the 160-entry page size is not a scene
/// limit. Moving or fading retained geometry updates transform pages without
/// retessellating or uploading vertex/index buffers.
pub struct WgpuRenderer<'w> {
    render_backend: RenderBackend<'w>,
    work_observer: Option<pax_runtime_api::RenderWorkObserver>,
    scene: HashMap<u32, RetainedNode>,
    opacity_scopes: HashMap<u32, Vec<OpacityScope>>,
    #[cfg(feature = "3d")]
    depth_planes: HashMap<u32, pax_runtime_api::DepthPlane>,
    #[cfg(feature = "3d")]
    coverage_nodes: HashMap<u32, pax_runtime_api::visibility::CoverageContext>,
    #[cfg(feature = "3d")]
    coverage_chart: Option<pax_runtime_api::visibility::RelationChart>,
    #[cfg(feature = "3d")]
    spatial: capture_scene::SpatialComposition,
    #[cfg(all(test, feature = "3d"))]
    pub(crate) force_ordered_spatial: bool,
    #[cfg(all(test, feature = "3d"))]
    pub(crate) split_depth_bands: bool,
    #[cfg(feature = "3d")]
    capture_scenes:
        HashMap<crate::render_backend::capture::CaptureKey, capture_scene::SpatialComposition>,
    // Each open recording and installed capture retains one reference per distinct ID.
    source_nodes: HashMap<u32, usize>,
    source_captures: HashMap<u32, SourceCapture>,
    source_recordings: Vec<SourceRecording>,
    #[cfg(feature = "shaders")]
    effect_captures: HashMap<u32, EffectCapture>,
    #[cfg(feature = "shaders")]
    effect_nodes: HashMap<u32, u32>,
    #[cfg(feature = "shaders")]
    effect_recordings: Vec<EffectRecording>,
    transform_arena: TransformArena,
    clip_arena: ClipArena,
    clip_owner_keys: HashMap<u32, Vec<ClipArenaKey>>,
    sorted_nodes: Vec<(i32, u32)>,
    order_dirty: bool,
    scene_dirty: bool,
    alpha_sources_dirty: bool,
    scene_lighting: GpuSceneLighting,
    lighting_dependencies: Option<LightingDependencies>,
    last_scene_lighting: Option<SceneLighting>,
    cached_images: HashMap<String, CachedImageEntry>,
    transform_stack: Vec<Transform2D>,
    projection: Option<pax_runtime_api::math::ProjectedPlane>,
    clip_stack: Vec<ClipReference>,
    saves: Vec<SceneStateSave>,
    current_node: Option<PendingNode>,
    tolerance: f32,
    vector_geometry_cache: SharedVectorGeometryCache,
    alpha_geometry: HashMap<u32, HashMap<(u64, u32), Rc<VertexBuffers<[f32; 2], u32>>>>,
    vector_resource_cache: SharedVectorResourceCache,
    resource_churn_stats: ResourceChurnStats,
    #[cfg(test)]
    pub(crate) split_opaque_batches: bool,
    #[cfg(all(test, feature = "3d"))]
    pub(crate) full_tile_stencils: bool,
    #[cfg(test)]
    pub(crate) opaque_batch_flushes: usize,
}

struct CachedImageEntry {
    texture: CachedTextureResource,
    version: u64,
    unsubmitted: bool,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct VectorGeometryCacheKey {
    geometry_signature: u64,
    tolerance_bits: u32,
}

struct CachedVectorGeometry {
    vertices: Vec<GpuVertex>,
    indices: Vec<u16>,
    bytes: usize,
    last_used: u64,
}

#[derive(Default)]
struct VectorGeometryCacheInsertStats {
    evicted_entries: u64,
    current_bytes: usize,
}

struct VectorGeometryCache {
    entries: HashMap<VectorGeometryCacheKey, CachedVectorGeometry>,
    // Retained Vec capacities and inline key/entry storage. HashMap spare
    // buckets, control bytes, and allocator overhead are not included.
    current_bytes: usize,
    max_bytes: usize,
    clock: u64,
}

impl Default for VectorGeometryCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            current_bytes: 0,
            max_bytes: MAX_VECTOR_GEOMETRY_CACHE_BYTES,
            clock: 0,
        }
    }
}

impl VectorGeometryCache {
    fn get(&mut self, key: &VectorGeometryCacheKey) -> Option<&CachedVectorGeometry> {
        self.clock = self.clock.wrapping_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.clock;
        Some(entry)
    }

    fn insert(
        &mut self,
        key: VectorGeometryCacheKey,
        vertices: Vec<GpuVertex>,
        indices: Vec<u16>,
    ) -> VectorGeometryCacheInsertStats {
        // Lyon reserves space beyond the written geometry. Keeping those Vecs
        // while charging only their lengths can exceed this cache's budget by
        // several times when animation introduces many small geometry versions.
        let bytes = cached_vector_geometry_bytes(vertices.capacity(), indices.capacity());
        if bytes > self.max_bytes {
            return VectorGeometryCacheInsertStats {
                current_bytes: self.current_bytes,
                ..Default::default()
            };
        }

        if let Some(previous) = self.entries.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(previous.bytes);
        }

        self.clock = self.clock.wrapping_add(1);
        self.current_bytes = self.current_bytes.saturating_add(bytes);
        self.entries.insert(
            key,
            CachedVectorGeometry {
                vertices,
                indices,
                bytes,
                last_used: self.clock,
            },
        );

        let mut stats = VectorGeometryCacheInsertStats {
            current_bytes: self.current_bytes,
            ..Default::default()
        };
        while self.current_bytes > self.max_bytes {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.current_bytes = self.current_bytes.saturating_sub(removed.bytes);
                stats.evicted_entries += 1;
            }
        }
        stats.current_bytes = self.current_bytes;
        stats
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct VectorResourceKey {
    tolerance_bits: u32,
    geometry_signatures: Vec<u64>,
    fill_signature: u64,
    primitive_signature: u64,
    transform_layout_signature: u64,
}

struct CachedVectorResource {
    resource: Rc<SharedRetainedVectorResource>,
    bytes: usize,
    last_used: u64,
}

#[derive(Default)]
struct VectorResourceCacheStats {
    evicted_entries: u64,
    current_bytes: usize,
}

struct VectorResourceCache {
    entries: HashMap<VectorResourceKey, CachedVectorResource>,
    current_bytes: usize,
    max_bytes: usize,
    clock: u64,
}

impl Default for VectorResourceCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            current_bytes: 0,
            max_bytes: MAX_VECTOR_RESOURCE_CACHE_BYTES,
            clock: 0,
        }
    }
}

impl VectorResourceCache {
    fn set_max_bytes(&mut self, max_bytes: usize) -> VectorResourceCacheStats {
        self.max_bytes = max_bytes.max(1);
        self.evict_if_needed()
    }

    fn get(&mut self, key: &VectorResourceKey) -> Option<Rc<SharedRetainedVectorResource>> {
        self.clock = self.clock.wrapping_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.clock;
        Some(Rc::clone(&entry.resource))
    }

    fn current_bytes(&self) -> usize {
        self.current_bytes
    }

    fn insert(
        &mut self,
        key: VectorResourceKey,
        resource: Rc<SharedRetainedVectorResource>,
        bytes: u64,
    ) -> VectorResourceCacheStats {
        let bytes = bytes as usize;
        if bytes > self.max_bytes {
            return VectorResourceCacheStats {
                current_bytes: self.current_bytes,
                ..Default::default()
            };
        }

        if let Some(previous) = self.entries.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(previous.bytes);
        }

        self.clock = self.clock.wrapping_add(1);
        self.current_bytes += bytes;
        self.entries.insert(
            key,
            CachedVectorResource {
                resource,
                bytes,
                last_used: self.clock,
            },
        );
        self.evict_if_needed()
    }

    fn remove_if_same(
        &mut self,
        key: &VectorResourceKey,
        resource: &Rc<SharedRetainedVectorResource>,
    ) -> Option<usize> {
        let entry = self.entries.get(key)?;
        if !Rc::ptr_eq(&entry.resource, resource) {
            return None;
        }
        let removed = self.entries.remove(key)?;
        self.current_bytes = self.current_bytes.saturating_sub(removed.bytes);
        // Release the cache's Rc here: returning the entry would keep the
        // resource shared while the caller tries an exclusive in-place update.
        Some(removed.bytes)
    }

    fn evict_if_needed(&mut self) -> VectorResourceCacheStats {
        let mut stats = VectorResourceCacheStats {
            current_bytes: self.current_bytes,
            ..Default::default()
        };
        while self.current_bytes > self.max_bytes {
            let Some(oldest_key) = self
                .entries
                .iter()
                .filter(|(_, entry)| Rc::strong_count(&entry.resource) == 1)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&oldest_key) {
                self.current_bytes = self.current_bytes.saturating_sub(removed.bytes);
                stats.evicted_entries += 1;
            }
        }
        stats.current_bytes = self.current_bytes;
        stats
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TransformArenaKey {
    node_id: u32,
    op_index: u32,
}

struct TransformArena {
    slots: Vec<GpuTransform>,
    entries: HashMap<TransformArenaKey, u32>,
    free_slots: Vec<u32>,
    next_slot: u32,
    dirty: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ClipArenaKey {
    Node {
        node_id: u32,
        clip_index: u32,
    },
    #[cfg(feature = "3d")]
    SpatialRegion(u64, usize),
    #[cfg(feature = "3d")]
    SolidOcclusion(u64, u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ClipReference {
    Alpha { owner: u32 },
    Stencil { clip_id: u32 },
    Scissor(ScissorRect),
}

struct ClipArenaEntry {
    geometry_signature: u64,
    geometry: VertexBuffers<stencil::Vertex, u32>,
    raster_bounds: Option<ScissorRect>,
}

struct ClipArena {
    slots: Vec<GpuTransform>,
    key_to_id: HashMap<ClipArenaKey, u32>,
    entries: HashMap<u32, ClipArenaEntry>,
    free_ids: Vec<u32>,
    next_id: u32,
    dirty: bool,
}

impl ClipArena {
    // This is a positive stencil stack. A clip with no triangles admits
    // no samples, regardless of the viewport, depth or camera transform.
    fn has_empty_stencil(&self, clips: &[ClipReference]) -> bool {
        clips.iter().any(|clip| match clip {
            ClipReference::Stencil { clip_id } => self
                .get(*clip_id)
                .is_some_and(|entry| entry.geometry.indices.is_empty()),
            _ => false,
        })
    }

    fn new() -> Self {
        Self {
            slots: Vec::new(),
            key_to_id: HashMap::new(),
            entries: HashMap::new(),
            free_ids: Vec::new(),
            next_id: 0,
            dirty: true,
        }
    }

    fn sync_clip(
        &mut self,
        node_id: u32,
        clip_index: u32,
        geometry_signature: u64,
        geometry: VertexBuffers<stencil::Vertex, u32>,
        transform: impl Into<GpuTransform>,
    ) -> Option<(ClipArenaKey, u32, bool)> {
        self.sync_key(
            ClipArenaKey::Node {
                node_id,
                clip_index,
            },
            geometry_signature,
            geometry,
            transform,
        )
    }

    fn sync_key(
        &mut self,
        key: ClipArenaKey,
        geometry_signature: u64,
        geometry: VertexBuffers<stencil::Vertex, u32>,
        transform: impl Into<GpuTransform>,
    ) -> Option<(ClipArenaKey, u32, bool)> {
        let clip_id = if let Some(clip_id) = self.key_to_id.get(&key).copied() {
            clip_id
        } else {
            let clip_id = self.free_ids.pop().unwrap_or_else(|| {
                let clip_id = self.next_id;
                self.next_id = self
                    .next_id
                    .checked_add(1)
                    .expect("clip ID space exhausted");
                self.slots.push(GpuTransform::default());
                clip_id
            });
            self.key_to_id.insert(key, clip_id);
            self.dirty = true;
            clip_id
        };

        let value = transform.into();
        let moved = self.slots[clip_id as usize] != value;
        if moved {
            self.slots[clip_id as usize] = value;
            self.dirty = true;
        }

        let mut coverage_changed = false;
        match self.entries.get_mut(&clip_id) {
            Some(entry) => {
                let reshaped = entry.geometry_signature != geometry_signature;
                coverage_changed = (moved || reshaped)
                    && (!entry.geometry.indices.is_empty() || !geometry.indices.is_empty());
                if reshaped {
                    entry.geometry_signature = geometry_signature;
                    entry.geometry = geometry;
                }
            }
            None => {
                self.entries.insert(
                    clip_id,
                    ClipArenaEntry {
                        geometry_signature,
                        geometry,
                        raster_bounds: None,
                    },
                );
                self.dirty = true;
            }
        }

        Some((key, clip_id, coverage_changed))
    }

    fn release_keys(&mut self, keys: &[ClipArenaKey]) {
        for key in keys {
            let Some(clip_id) = self.key_to_id.remove(key) else {
                continue;
            };
            self.entries.remove(&clip_id);
            self.slots[clip_id as usize] = GpuTransform::default();
            self.free_ids.push(clip_id);
            self.dirty = true;
        }
    }

    fn get(&self, clip_id: u32) -> Option<&ClipArenaEntry> {
        self.entries.get(&clip_id)
    }

    fn flush_to_gpu<'w>(&mut self, render_backend: &mut RenderBackend<'w>) {
        if !self.dirty {
            return;
        }
        render_backend.update_scene_clip_transforms(&self.slots);
        self.dirty = false;
    }
}

impl TransformArena {
    fn new() -> Self {
        Self {
            slots: vec![GpuTransform::default()],
            entries: HashMap::new(),
            free_slots: Vec::new(),
            next_slot: 1,
            dirty: true,
        }
    }

    fn sync_node(
        &mut self,
        node_id: u32,
        local_transforms: &[GpuTransform],
    ) -> (Vec<TransformArenaKey>, Vec<u32>) {
        let mut keys = Vec::with_capacity(local_transforms.len().saturating_sub(1));
        let mut ids = Vec::with_capacity(local_transforms.len());
        ids.push(0);
        for (transform_index, transform) in local_transforms.iter().enumerate().skip(1) {
            let key = TransformArenaKey {
                node_id,
                op_index: (transform_index - 1) as u32,
            };
            let slot = self.entries.get(&key).copied().unwrap_or_else(|| {
                let slot = self.free_slots.pop().unwrap_or_else(|| {
                    let slot = self.next_slot;
                    self.next_slot = self
                        .next_slot
                        .checked_add(1)
                        .expect("transform ID space exhausted");
                    self.slots.push(GpuTransform::default());
                    slot
                });
                self.entries.insert(key, slot);
                self.dirty = true;
                slot
            });
            if self.slots[slot as usize] != *transform {
                self.slots[slot as usize] = *transform;
                self.dirty = true;
            }
            keys.push(key);
            ids.push(slot);
        }
        (keys, ids)
    }

    fn release_keys(&mut self, keys: &[TransformArenaKey]) {
        for key in keys {
            if let Some(slot) = self.entries.remove(key) {
                if slot != 0 {
                    self.free_slots.push(slot);
                }
            }
        }
    }

    fn flush_to_gpu<'w>(&mut self, render_backend: &mut RenderBackend<'w>) {
        if !self.dirty {
            return;
        }
        render_backend.update_scene_transforms(&self.slots);
        self.dirty = false;
    }
}

impl<'w> WgpuRenderer<'w> {
    /// Create a retained renderer around a low-level `RenderBackend`.
    pub fn new(render_backend: RenderBackend<'w>) -> Self {
        Self {
            render_backend,
            work_observer: None,
            tolerance: DEFAULT_TESSELLATION_TOLERANCE, // TODO expose as option
            scene: HashMap::new(),
            opacity_scopes: HashMap::new(),
            #[cfg(feature = "3d")]
            depth_planes: HashMap::new(),
            #[cfg(feature = "3d")]
            coverage_nodes: HashMap::new(),
            #[cfg(feature = "3d")]
            coverage_chart: None,
            #[cfg(feature = "3d")]
            spatial: Default::default(),
            #[cfg(all(test, feature = "3d"))]
            force_ordered_spatial: false,
            #[cfg(all(test, feature = "3d"))]
            split_depth_bands: false,
            #[cfg(feature = "3d")]
            capture_scenes: HashMap::new(),
            source_nodes: HashMap::new(),
            source_captures: HashMap::new(),
            source_recordings: Vec::new(),
            #[cfg(feature = "shaders")]
            effect_captures: HashMap::new(),
            #[cfg(feature = "shaders")]
            effect_nodes: HashMap::new(),
            #[cfg(feature = "shaders")]
            effect_recordings: Vec::new(),
            transform_arena: TransformArena::new(),
            clip_arena: ClipArena::new(),
            clip_owner_keys: HashMap::new(),
            sorted_nodes: Vec::new(),
            order_dirty: false,
            scene_dirty: false,
            alpha_sources_dirty: false,
            scene_lighting: GpuSceneLighting::default(),
            lighting_dependencies: None,
            last_scene_lighting: None,
            cached_images: HashMap::new(),
            transform_stack: vec![Transform2D::identity()],
            projection: None,
            clip_stack: Vec::new(),
            saves: vec![],
            current_node: None,
            vector_geometry_cache: Rc::new(RefCell::new(VectorGeometryCache::default())),
            alpha_geometry: HashMap::new(),
            vector_resource_cache: Rc::new(RefCell::new(VectorResourceCache::default())),
            resource_churn_stats: ResourceChurnStats::default(),
            #[cfg(test)]
            split_opaque_batches: false,
            #[cfg(all(test, feature = "3d"))]
            full_tile_stencils: false,
            #[cfg(test)]
            opaque_batch_flushes: 0,
        }
    }

    /// Share vector resource caches with another renderer for the same logical layer.
    pub fn share_vector_caches_from(&mut self, other: &Self) {
        self.vector_geometry_cache = Rc::clone(&other.vector_geometry_cache);
        self.vector_resource_cache = Rc::clone(&other.vector_resource_cache);
    }

    /// Inspect current cache charges and Rust ownership without changing LRU order.
    ///
    /// This explicitly requested snapshot scans resource entries without allocating or
    /// cloning their owners. Normal rendering does not call it; opt-in native memory
    /// diagnostics call it only at their reporting cadence. It is not GPU residency.
    pub fn vector_cache_memory_snapshot(&self) -> VectorCacheMemorySnapshot {
        snapshot_vector_caches(&self.vector_geometry_cache, &self.vector_resource_cache)
    }

    pub fn set_vector_resource_cache_max_bytes(&mut self, max_bytes: usize) {
        let stats = self
            .vector_resource_cache
            .borrow_mut()
            .set_max_bytes(max_bytes);
        self.merge_vector_resource_cache_stats(stats);
    }

    pub fn shared_gpu_context_id(&self) -> usize {
        self.render_backend.shared_context_id()
    }

    /// Returns the current offscreen output, when using `RenderBackend::to_texture`.
    ///
    /// Call after `flush`, then submit a copy on the shared device's queue before
    /// drawing the next frame. This is a mutable retained target, not an immutable
    /// compositor lease. A resize replaces the texture without invalidating old
    /// handles retained by queued copies.
    pub fn output_texture(&self) -> Option<wgpu::Texture> {
        self.render_backend.output_texture()
    }

    /// Reuse this logical layer's GPU context when creating another physical tile.
    /// The returned handle keeps the device and pipelines alive, not this tile's surface or scene.
    pub fn shared_gpu_context(&self) -> crate::render_backend::SharedGpuContext {
        self.render_backend.shared_context()
    }

    /// Allow complete retained redraws to borrow idle color and stencil attachments.
    /// This tile keeps its own resolved output and clipping geometry.
    #[doc(hidden)]
    pub fn enable_shared_surface_samples(&mut self) {
        self.render_backend.enable_shared_surface_samples();
    }

    /// Nominal bytes in this tile's primary color samples and depth/stencil attachment.
    /// Tiles sharing an attachment divide its bytes equally for residency estimates.
    /// A displayed image and retained scene can survive release of these attachments.
    pub fn surface_scratch_bytes(&self) -> u64 {
        self.render_backend.surface_scratch_bytes()
    }

    /// Bytes that a successful release would free at the current owner count.
    #[doc(hidden)]
    pub fn exclusive_surface_scratch_bytes(&self) -> u64 {
        self.render_backend.exclusive_surface_scratch_bytes()
    }

    /// Release a quiescent tile's primary color samples and depth/stencil storage.
    ///
    /// Its resolved output, retained drawings and shared resources remain available.
    /// A clean flush keeps the previous front. A changed scene, screenshot or resize
    /// replays the tile from a clear before publishing fresh pixels.
    pub fn try_release_surface_scratch(&mut self) -> crate::render_backend::SurfaceScratchRelease {
        use crate::render_backend::SurfaceScratchRelease;

        // Completed retained edits replay the whole surface on the next flush.
        // Their dirty bit must survive the release along with their recordings.
        if self.has_open_recording() {
            return SurfaceScratchRelease::Busy;
        }
        self.render_backend.try_release_surface_scratch()
    }

    fn has_open_recording(&self) -> bool {
        #[cfg(feature = "shaders")]
        if !self.effect_recordings.is_empty() {
            return true;
        }
        self.current_node.is_some() || !self.source_recordings.is_empty()
    }

    /// Return and reset accumulated resource churn counters.
    pub fn take_resource_churn_stats(&mut self) -> ResourceChurnStats {
        std::mem::take(&mut self.resource_churn_stats)
    }

    /// Current transform at the top of the render-state stack.
    pub fn current_transform(&self) -> Transform2D {
        self.transform_stack
            .last()
            .copied()
            .unwrap_or_else(Transform2D::identity)
    }

    /// Set the base transform for the physical surface tile being rendered.
    pub fn set_surface_transform(&mut self, transform: Transform2D) {
        // A logical Pax layer may fan out to multiple physical browser canvases. Keep the tile's
        // content-space translation as the base transform so retained node transforms remain
        // tile-agnostic and flush/reset preserves the per-surface coordinate space.
        let changed = self.transform_stack.first() != Some(&transform);
        if let Some(base_transform) = self.transform_stack.first_mut() {
            *base_transform = transform;
        } else {
            self.transform_stack.push(transform);
        }
        // Geometry includes the physical tile's base transform. Lighting is
        // authored in logical-layer space, so retargeting must update its inverse
        // mapping even when no light property changed.
        if changed && self.last_scene_lighting.is_some() {
            self.refresh_scene_lighting();
        }
        self.scene_dirty = true;
        self.clip_stack.clear();
        self.saves.clear();
    }

    /// Drop retained scene state for a surface that has been rebound to a new tile origin.
    pub fn reset_retained_scene(&mut self) {
        self.resource_churn_stats.retained_scene_resets += 1;
        // Reusing a physical browser surface for a different tile origin is only safe if the
        // retained scene is truly origin-agnostic. The current retained vector path still caches
        // per-node transforms/resources against the previous slot assignment, so drop that state
        // and let the engine replay dirty canvas nodes into the reassigned surface.
        self.scene.clear();
        self.lighting_dependencies = None;
        self.opacity_scopes.clear();
        #[cfg(feature = "3d")]
        {
            self.depth_planes.clear();
            self.coverage_nodes.clear();
            self.coverage_chart = None;
            self.spatial = Default::default();
            self.capture_scenes.clear();
        }
        self.source_nodes.clear();
        self.source_captures.clear();
        self.source_recordings.clear();
        self.alpha_sources_dirty = false;
        #[cfg(feature = "shaders")]
        {
            self.effect_captures.clear();
            self.effect_nodes.clear();
            self.effect_recordings.clear();
        }
        self.render_backend.reset_captures();
        self.render_backend.alpha_mesh_pages.clear();
        self.transform_arena = TransformArena::new();
        self.clip_arena = ClipArena::new();
        self.clip_owner_keys.clear();
        self.sorted_nodes.clear();
        self.order_dirty = false;
        self.scene_dirty = true;
        self.clip_stack.clear();
        self.saves.clear();
        self.current_node = None;
    }

    /// Queue a stroked vector path into the current retained node.
    pub fn stroke_path(&mut self, path: Path, stroke: Stroke) {
        self.stroke_path_with_opacity(path, stroke, 1.0);
    }

    /// Queue a stroked vector path with an extra opacity multiplier.
    pub fn stroke_path_with_opacity(&mut self, path: Path, stroke: Stroke, opacity: f32) {
        self.stroke_path_with_material_and_opacity(path, stroke, Material::default(), opacity);
    }

    /// Queue a stroked vector path with material response and an extra opacity multiplier.
    pub fn stroke_path_with_material_and_opacity(
        &mut self,
        path: Path,
        stroke: Stroke,
        material: Material,
        opacity: f32,
    ) {
        self.stroke_path_with_draw_range_and_material_and_opacity(
            path,
            stroke,
            material,
            opacity,
            DrawRange::disabled(),
        );
    }

    /// Queue a stroked vector path with material response, opacity, and optional smoothing.
    pub fn stroke_path_with_material_and_opacity_and_smoothing(
        &mut self,
        path: Path,
        stroke: Stroke,
        material: Material,
        opacity: f32,
        smoothing: PathSmoothing,
    ) {
        self.stroke_path_with_draw_range_and_material_and_opacity_and_smoothing(
            path,
            stroke,
            material,
            opacity,
            DrawRange::disabled(),
            smoothing,
        );
    }

    /// Queue a draw-ranged stroked vector path with material response and an extra opacity multiplier.
    pub fn stroke_path_with_draw_range_and_material_and_opacity(
        &mut self,
        path: Path,
        stroke: Stroke,
        material: Material,
        opacity: f32,
        draw_range: DrawRange,
    ) {
        self.stroke_path_with_draw_range_and_material_and_opacity_and_smoothing(
            path,
            stroke,
            material,
            opacity,
            draw_range,
            PathSmoothing::None,
        );
    }

    /// Queue a draw-ranged stroked vector path with material response, opacity, and optional smoothing.
    pub fn stroke_path_with_draw_range_and_material_and_opacity_and_smoothing(
        &mut self,
        path: Path,
        stroke: Stroke,
        material: Material,
        opacity: f32,
        draw_range: DrawRange,
        smoothing: PathSmoothing,
    ) {
        let current_transform = self.current_transform();
        let projection = self.projection;
        let light_mask = self
            .current_node
            .as_ref()
            .map(|node| node.light_mask)
            .unwrap_or(0);
        let geometry_signature = hash_vector_path(
            &path,
            PendingVectorOpKind::Stroke(stroke.weight, stroke.cap, stroke.join),
            smoothing,
        );
        let Some(PendingNode {
            kind: PendingNodeKind::Vector(buffers),
            #[cfg(feature = "3d")]
            lighting_surface,
            ..
        }) = self.ensure_vector_node()
        else {
            return;
        };
        buffers.ops.push(PendingVectorOp {
            path_bounds: path_control_bounds(&path),
            #[cfg(feature = "3d")]
            lighting_surface: *lighting_surface,
            path,
            fill: stroke.fill,
            material,
            light_mask,
            transform: current_transform,
            projection,
            opacity,
            kind: PendingVectorOpKind::Stroke(stroke.weight, stroke.cap, stroke.join),
            geometry_signature,
            draw_range,
            smoothing,
        });
    }

    /// Queue a filled vector path into the current retained node.
    pub fn fill_path(&mut self, path: Path, fill: Fill) {
        self.fill_path_with_opacity(path, fill, 1.0);
    }

    /// Queue a filled vector path with an extra opacity multiplier.
    pub fn fill_path_with_opacity(&mut self, path: Path, fill: Fill, opacity: f32) {
        self.fill_path_with_material_and_opacity(path, fill, Material::default(), opacity);
    }

    /// Queue a filled vector path with material response and an extra opacity multiplier.
    pub fn fill_path_with_material_and_opacity(
        &mut self,
        path: Path,
        fill: Fill,
        material: Material,
        opacity: f32,
    ) {
        self.fill_path_with_material_and_opacity_and_smoothing(
            path,
            fill,
            material,
            opacity,
            PathSmoothing::None,
        );
    }

    /// Queue a filled vector path with material response, opacity, and optional smoothing.
    pub fn fill_path_with_material_and_opacity_and_smoothing(
        &mut self,
        path: Path,
        fill: Fill,
        material: Material,
        opacity: f32,
        smoothing: PathSmoothing,
    ) {
        let current_transform = self.current_transform();
        let projection = self.projection;
        let light_mask = self
            .current_node
            .as_ref()
            .map(|node| node.light_mask)
            .unwrap_or(0);
        let geometry_signature = hash_vector_path(&path, PendingVectorOpKind::Fill, smoothing);
        let Some(PendingNode {
            kind: PendingNodeKind::Vector(buffers),
            #[cfg(feature = "3d")]
            lighting_surface,
            ..
        }) = self.ensure_vector_node()
        else {
            return;
        };
        buffers.ops.push(PendingVectorOp {
            path_bounds: path_control_bounds(&path),
            #[cfg(feature = "3d")]
            lighting_surface: *lighting_surface,
            path,
            fill,
            material,
            light_mask,
            transform: current_transform,
            projection,
            opacity,
            kind: PendingVectorOpKind::Fill,
            geometry_signature,
            draw_range: DrawRange::disabled(),
            smoothing,
        });
    }

    /// Upload changed surface-local lighting, returning whether retained pixels need redraw.
    /// Only lights used by this surface's lit vector draws invalidate its contents.
    /// Repeating the same value does not upload a uniform or dirty the scene.
    /// Each new renderer receives its own initial upload, even for default lighting.
    pub fn set_scene_lighting(&mut self, lighting: SceneLighting) -> bool {
        if self.last_scene_lighting.as_ref() == Some(&lighting) {
            return false;
        }
        self.last_scene_lighting = Some(lighting);
        self.refresh_scene_lighting()
    }

    fn refresh_scene_lighting(&mut self) -> bool {
        let lighting = self.last_scene_lighting.as_ref().unwrap();
        let base = self.transform_stack.first().copied().unwrap_or_default();
        let gpu_lighting = lighting::to_gpu_tile_lighting(lighting, base);
        let dependencies = self.lighting_dependencies();
        // A detached source can illuminate a mask or an effect inside the tile
        // from outside its bounds. Its capture keeps the full dependencies.
        let out_of_range = self.source_nodes.is_empty()
            && dependencies.outside_point_lights(
                &self.scene_lighting,
                &gpu_lighting,
                self.viewport_bounds(),
            );
        let changed = !out_of_range
            && dependencies.signature(&self.scene_lighting)
                != dependencies.signature(&gpu_lighting);
        if changed && self.work_observer.is_some() {
            self.observe_lighting_change(&gpu_lighting);
        }
        // Keep uniforms current even without recipients. A later draw must see the
        // latest light values without requiring another lighting property change.
        self.render_backend.set_scene_lighting(gpu_lighting);
        self.scene_lighting = gpu_lighting;
        self.scene_dirty |= changed;
        changed
    }

    /// Observe work only during an explicit diagnostic window. Installing or
    /// removing a sink does not invalidate retained contents.
    pub fn set_render_work_observer(
        &mut self,
        observer: Option<pax_runtime_api::RenderWorkObserver>,
    ) {
        self.work_observer = observer;
    }

    fn observe_work(&self, node: Option<u32>, operation: &'static str, count: u64, pixels: u64) {
        if count == 0 && pixels == 0 {
            return;
        }
        if let Some(observer) = &self.work_observer {
            observer(pax_runtime_api::RenderWorkObservation {
                node,
                operation,
                count,
                pixels,
                ..Default::default()
            });
        }
    }

    fn work_span_start(&self) -> Option<web_time::Instant> {
        self.work_observer.as_ref().map(|_| web_time::Instant::now())
    }

    fn finish_work_span(&self, operation: &'static str, start: Option<web_time::Instant>) {
        if let (Some(observer), Some(start)) = (&self.work_observer, start) {
            observer(pax_runtime_api::RenderWorkObservation {
                operation,
                count: 1,
                cpu_ms: start.elapsed().as_secs_f64() * 1000.0,
                ..Default::default()
            });
        }
    }

    pub fn clear(&mut self) {
        self.scene_dirty = true;
        self.render_backend.clear();
    }

    /// Return to the surface's base transform between independent logical drawing programs.
    /// Retained nodes, resources, and the tile's pixels remain intact.
    pub fn reset_drawing_state(&mut self) {
        debug_assert!(self.source_recordings.is_empty());
        self.transform_stack.truncate(1);
        self.projection = None;
        self.clip_stack.clear();
        self.saves.clear();
        self.current_node = None;
    }

    /// Image identity and version must identify the same pixels across renderers sharing a GPU
    /// context. Change the version when replacing image content.
    pub fn draw_image(&mut self, image_key: &str, image_version: u64, image: &Image, rect: Box2D) {
        self.draw_image_with_opacity(image_key, image_version, image, rect, 1.0);
    }

    /// Report a missing CPU image dependency to opt-in backend diagnostics.
    pub fn trace_image_pending(&mut self, node: u32, path: &str) {
        self.render_backend
            .trace_image_event("image-waiting-decoded", node, path, 0, 0);
    }

    /// Multiplies source pixel alpha by `opacity` without reuploading the texture.
    /// Sibling tiles share resident image pixels, but keep their own draw bindings.
    /// Identity/version follows the same contract as [`Self::draw_image`].
    pub fn draw_image_with_opacity(
        &mut self,
        image_key: &str,
        image_version: u64,
        image: &Image,
        rect: Box2D,
        opacity: f32,
    ) {
        let needs_binding = self
            .cached_images
            .get(image_key)
            .map(|entry| {
                entry.version != image_version
                    || entry.texture.width != image.pixel_width
                    || entry.texture.height != image.pixel_height
            })
            .unwrap_or(true);
        if needs_binding {
            // A culled source can replace the image used by a visible drawing.
            // A flush also releases bindings for keys no longer used on this tile.
            self.scene_dirty = true;
            let (texture, uploaded) = self.render_backend.create_cached_texture(
                image_key,
                image_version,
                &image.rgba,
                image.pixel_width,
                image.pixel_height,
            );
            if uploaded {
                self.resource_churn_stats.texture_creates += 1;
                self.resource_churn_stats.texture_upload_bytes += image.rgba.len() as u64;
            } else {
                self.resource_churn_stats.texture_cache_hits += 1;
            }
            self.render_backend.trace_image_event(
                if uploaded {
                    "image-upload"
                } else {
                    "image-gpu-cache-hit"
                },
                self.current_node.as_ref().map_or(0, |node| node.id),
                image_key,
                image_version,
                if uploaded { image.rgba.len() } else { 0 },
            );
            self.cached_images.insert(
                image_key.to_owned(),
                CachedImageEntry {
                    unsubmitted: true,
                    texture,
                    version: image_version,
                },
            );
        }
        let transform = self.current_transform();
        let projection = self.projection;
        let clip_stack = self.clip_stack.clone();
        let bounds = projection.map_or_else(
            || transform_box(rect, &transform),
            |p| projected_box(rect, p),
        );
        let mut signature = DefaultHasher::new();
        image_key.hash(&mut signature);
        image_version.hash(&mut signature);
        if let Some(plane) = projection {
            plane
                .matrix()
                .coeffs()
                .map(f64::to_bits)
                .hash(&mut signature);
            plane.clips_depth().hash(&mut signature);
            plane
                .camera_clip_rows()
                .map(|r| r.map(f64::to_bits))
                .hash(&mut signature);
        }
        for value in transform
            .to_array()
            .into_iter()
            .chain([rect.min.x, rect.min.y, rect.max.x, rect.max.y, opacity])
        {
            value.to_bits().hash(&mut signature);
        }
        let Some(current_node) = self.current_node.as_mut() else {
            return;
        };
        let signature = signature.finish();
        let unchanged = matches!(self.scene.get(&current_node.id), Some(RetainedNode::Image(node)) if node.signature == signature);
        if !unchanged {
            self.render_backend.trace_image_event(
                "image-draw-ready",
                current_node.id,
                image_key,
                image_version,
                0,
            );
        }
        let draw = if unchanged {
            None
        } else {
            self.resource_churn_stats.image_draw_creates += 1;
            Some(if let Some(plane) = projection {
                self.render_backend.create_projected_image_draw(
                    image_key.to_owned(),
                    plane,
                    rect,
                    opacity.clamp(0., 1.),
                )
            } else {
                self.render_backend.create_image_draw(
                    image_key.to_owned(),
                    transform,
                    rect,
                    opacity.clamp(0., 1.),
                )
            })
        };
        current_node.kind = PendingNodeKind::Image(PendingImageNode {
            signature,
            draw,
            clip_stack,
            bounds,
        });
    }

    pub fn flush(&mut self) {
        self.flush_internal(false);
    }

    pub fn flush_deferred(&mut self) {
        self.flush_internal(true);
    }

    fn flush_internal(&mut self, defer_submit: bool) {
        self.resource_churn_stats.flushes += 1;
        #[cfg(feature = "shaders")]
        for recording in &mut self.effect_recordings {
            // An explicit flush inside a replay must paint the intermediate source.
            self.scene_dirty |= std::mem::take(&mut recording.check_damage_after_replay);
        }
        // A caller can explicitly draw while recording an effect. That draw
        // observes the current plane and becomes the baseline for its end.
        #[cfg(all(feature = "shaders", feature = "3d"))]
        for recording in &mut self.effect_recordings {
            let plane = self.depth_planes.get(&recording.owner).copied();
            self.scene_dirty |= std::mem::replace(&mut recording.previous_depth, plane) != plane;
        }
        let active_alpha_masks = self.retain_reachable_sources();
        // Detached draws can only affect this output through a surviving
        // receiver. An explicit flush inside an open source can see partial work.
        self.scene_dirty |= std::mem::take(&mut self.alpha_sources_dirty)
            && (!active_alpha_masks.is_empty() || !self.source_recordings.is_empty());
        self.render_backend.alpha_masks.retain(&active_alpha_masks);
        self.render_backend
            .alpha_mesh_pages
            .retain(|id, _| active_alpha_masks.contains(id));
        self.alpha_geometry
            .retain(|owner, _| active_alpha_masks.contains(owner));
        if !self.scene_dirty {
            self.transform_stack.truncate(1);
            self.projection = None;
            self.clip_stack.clear();
            self.saves.clear();
            self.current_node = None;
            return;
        }
        if self.order_dirty {
            self.sorted_nodes = self
                .scene
                .iter()
                .map(|(node_id, node)| (node.z_index(), *node_id))
                .collect();
            self.sorted_nodes.sort_unstable();
            self.order_dirty = false;
        }
        // Prune on both mixed and vector-only paths so removed images release their shared leases.
        self.cached_images.retain(|image_key, binding| {
            binding.unsubmitted = false;
            self.scene.values().any(|node| {
                matches!(
                    node,
                    RetainedNode::Image(image_node)
                        if image_node.draw.resource.image_key == *image_key
                )
            })
        });
        if self.should_use_vector_scene_batch() {
            #[cfg(feature = "3d")]
            {
                self.spatial.opaque_depth.clear();
                self.retire_capture_scenes(&HashSet::new());
            }
            self.render_backend.retain_captures(&HashSet::new());
            self.resource_churn_stats.vector_batch_flushes += 1;
            self.flush_vector_scene_batch(defer_submit);
            self.scene_dirty = false;
            self.transform_stack.truncate(1);
            self.projection = None;
            self.clip_stack.clear();
            self.saves.clear();
            self.current_node = None;
            return;
        }
        self.render_backend.ensure_frame_cleared();
        let preparation = self.work_span_start();
        self.ensure_vector_resources_for_immediate_scene();
        self.transform_arena.flush_to_gpu(&mut self.render_backend);
        self.clip_arena.flush_to_gpu(&mut self.render_backend);
        self.finish_work_span("retained resource preparation", preparation);
        self.resource_churn_stats.retained_nodes_considered += self.sorted_nodes.len() as u64;
        // Each retained renderer represents one physical surface tile. Cull retained nodes against
        // that tile-local viewport before batching so newly revealed tiles do not replay the full
        // layer scene.
        #[cfg(feature = "shaders")]
        let effects = self.effect_plan();
        let mut active = self.render_alpha_sources(
            &active_alpha_masks,
            #[cfg(feature = "shaders")]
            &effects,
        );
        #[cfg(feature = "shaders")]
        active.extend(self.render_effects(&effects));
        #[cfg(feature = "3d")]
        self.draw_spatial_scene(&mut active, true);
        #[cfg(not(feature = "3d"))]
        {
            let plan = self.opacity_plan();
            opacity::collect_opacity_group_keys(&plan, &mut active);
            self.draw_opacity_plan(&plan, true);
        }
        #[cfg(feature = "3d")]
        self.retire_capture_scenes(&active);
        self.render_backend.retain_captures(&active);
        #[cfg_attr(not(feature = "3d"), allow(unused_mut))]
        let mut active_clip_signatures =
            collect_active_clip_signatures(&self.scene, &self.clip_arena);
        #[cfg(feature = "3d")]
        for key in self.composition_clip_keys() {
            if let Some(id) = self.clip_arena.key_to_id.get(key) {
                active_clip_signatures.insert(self.clip_arena.entries[id].geometry_signature);
            }
        }
        self.render_backend
            .retain_stencil_resources(&active_clip_signatures);
        self.finish_backend_frame(defer_submit);
        self.scene_dirty = false;
        self.transform_stack.truncate(1);
        self.projection = None;
        self.clip_stack.clear();
        self.saves.clear();
        self.current_node = None;
    }

    fn draw_retained_nodes(&mut self, node_ids: &[u32], finish_surface: bool) {
        let preparation = self.work_span_start();
        let viewport_bounds = self.viewport_bounds();
        let mut current_clip_stack: Vec<u32> = Vec::new();
        let mut current_batch: Vec<RetainedDraw<'_>> = Vec::new();
        let mut segments = Vec::new();
        let mut current_batch_clip_stack: Option<Vec<ClipReference>> = None;
        for node_id in node_ids {
            let Some(node) = self.scene.get(node_id) else {
                continue;
            };
            if !node.intersects_bounds(&viewport_bounds) {
                continue;
            }
            self.resource_churn_stats.retained_nodes_visible += 1;
            #[cfg(feature = "3d")]
            let effective_clips = self.spatial_paint_clips(
                *node_id,
                node,
                self.spatial.region.map(|(_, _, clip_id)| clip_id),
            );
            #[cfg(not(feature = "3d"))]
            let effective_clips = node.clip_stack().to_vec();
            if let Some(batch_clip_stack) = current_batch_clip_stack.as_ref() {
                if !clip_stacks_match(batch_clip_stack, &effective_clips) {
                    record_retained_batch_stats(&mut self.resource_churn_stats, &current_batch);
                    if !current_batch.is_empty() {
                        push_retained_segment(
                            &mut segments,
                            &mut current_clip_stack,
                            batch_clip_stack,
                            &self.clip_arena,
                            std::mem::take(&mut current_batch),
                        );
                    }
                    current_batch_clip_stack = Some(effective_clips.clone());
                }
            } else {
                current_batch_clip_stack = Some(effective_clips.clone());
            }
            match node {
                #[cfg(feature = "3d")]
                RetainedNode::Solid(node) => {
                    if let Some(resource) = &node.resource {
                        if let Some(RetainedDraw::Solid(first, count)) = current_batch.last_mut() {
                            if first.followed_by(*count, resource) {
                                *count += 1;
                                continue;
                            }
                        }
                        current_batch.push(RetainedDraw::Solid(resource, 1));
                    }
                }
                #[cfg(feature = "shaders")]
                RetainedNode::Effect(node) => {
                    if node.visible {
                        current_batch.push(RetainedDraw::Effect(node.id));
                    }
                }
                RetainedNode::Vector(node) => {
                    let Some(resource) = node.resource.as_ref() else {
                        continue;
                    };
                    if !resource.is_drawable() {
                        continue;
                    }
                    #[cfg(feature = "3d")]
                    if self.spatial.opaque_depth_active {
                        current_batch.push(RetainedDraw::OpaqueVector(
                            resource,
                            &self.spatial.opaque_depth[node_id],
                        ));
                        self.resource_churn_stats.opaque_depth_draws += 1;
                        continue;
                    }
                    current_batch.push(RetainedDraw::Vector(resource));
                }
                RetainedNode::Image(node) => {
                    let Some(texture) = self.cached_images.get(&node.draw.resource.image_key)
                    else {
                        continue;
                    };
                    current_batch.push(RetainedDraw::Image {
                        texture: &texture.texture,
                        draw: &node.draw,
                    });
                }
            }
        }
        if let Some(batch_clip_stack) = current_batch_clip_stack.as_ref() {
            record_retained_batch_stats(&mut self.resource_churn_stats, &current_batch);
            if !current_batch.is_empty() {
                push_retained_segment(
                    &mut segments,
                    &mut current_clip_stack,
                    batch_clip_stack,
                    &self.clip_arena,
                    std::mem::take(&mut current_batch),
                );
            }
        }
        self.finish_work_span("retained draw preparation", preparation);
        let encoding = self.work_span_start();
        self.render_backend.draw_retained_segments(segments, finish_surface);
        self.finish_work_span("retained command encoding", encoding);
    }

    /// Updates group presentation without changing a node's paint or image resources.
    pub fn set_node_opacity_scopes(&mut self, node_id: u32, scopes: &[OpacityScope]) {
        if self.opacity_scopes.get(&node_id).map_or(&[][..], Vec::as_slice) == scopes {
            return;
        }
        if scopes.is_empty() {
            self.opacity_scopes.remove(&node_id);
        } else {
            self.opacity_scopes.insert(node_id, scopes.to_vec());
        }
        // The effect owner and its private source can move and fade together.
        // Keep the new opacity for reveal. The pending extent check includes
        // overflowing children and filter support, even when opacity crosses zero.
        #[cfg(feature = "shaders")]
        if self.effect_recordings.last().is_some_and(|recording| {
            recording.check_damage_after_replay && recording.owner == node_id
        }) || self.defers_effect_source_damage(node_id)
        {
            return;
        }
        self.note_node_paint_damage(node_id);
    }

    pub fn save(&mut self) {
        self.saves.push(SceneStateSave {
            transform_depth: self.transform_stack.len(),
            clip_depth: self.clip_stack.len(),
            projection: self.projection,
        });
    }

    pub fn restore(&mut self) {
        if let Some(save) = self.saves.pop() {
            self.transform_stack.truncate(save.transform_depth);
            self.clip_stack.truncate(save.clip_depth);
            self.projection = save.projection;
        }
    }

    pub fn transform(&mut self, transform: Transform2D) {
        if let Some(projection) = &mut self.projection {
            *projection = projection.pre_affine(kurbo_affine(transform));
        }
        self.transform_stack
            .push(transform.then(&self.current_transform()));
    }

    /// Applies homogeneous geometry after the current affine tile/capture mapping.
    pub fn project(&mut self, plane: pax_runtime_api::math::ProjectedPlane) {
        assert!(
            cfg!(feature = "3d"),
            "Perspective rendering requires the 3d feature"
        );
        assert!(
            self.projection.is_none(),
            "compose projected surfaces before drawing"
        );
        self.projection = Some(plane.post_affine(kurbo_affine(self.current_transform())));
    }

    /// Paint coordinates remain local under perspective; the shader interpolates
    /// them with the same homogeneous w as the surface.
    pub fn paint_transform(&self) -> Transform2D {
        if self.projection.is_some() {
            Transform2D::identity()
        } else {
            self.current_transform()
        }
    }

    pub fn clip(&mut self, path: Path) {
        let transform = self.current_transform();
        let Some(current_node) = self.current_node.as_mut() else {
            log::warn!("clip called without an active node");
            return;
        };
        if let Some(scissor) = self
            .projection
            .is_none()
            .then(|| axis_aligned_rect_scissor(&path, &transform, self.render_backend.globals.dpr))
            .flatten()
        {
            self.clip_stack.push(ClipReference::Scissor(scissor));
            return;
        }
        let geometry = tessellate_clip_geometry(&path, self.tolerance);
        let geometry_signature = hash_clip_geometry(&geometry);
        let clip_index = current_node.owned_clip_keys.len() as u32;
        // Compare the final transform once. A temporary affine value would make
        // an unchanged projected stencil appear to move on every replay.
        #[cfg(feature = "3d")]
        let transform = self.projection.map_or_else(
            || GpuTransform::from(transform),
            |plane| GpuTransform::projected(plane, 1.),
        );
        let Some((clip_key, clip_id, coverage_changed)) = self.clip_arena.sync_clip(
            current_node.id,
            clip_index,
            geometry_signature,
            geometry,
            transform,
        ) else {
            return;
        };
        current_node.owned_clip_keys.push(clip_key);
        let clip = ClipReference::Stencil { clip_id };
        self.clip_stack.push(clip);
        if coverage_changed && !self.scene_dirty {
            // A moving or reshaped stencil keeps its ID, so a retained shader
            // can reuse its output but still needs to be composited again.
            // A detached source can be sampled beyond the viewport.
            let viewport = self.viewport_bounds();
            self.scene_dirty = self.scene.iter().any(|(id, node)| {
                if !node.clip_stack().contains(&clip) {
                    return false;
                }
                // The clip can only shrink an unchanged source extent. Its
                // private filter already tested the whole sampling domain.
                #[cfg(feature = "shaders")]
                if self.culled_effect_contains_source(*id, node.bounds(), node.bounds()) {
                    return false;
                }
                node.intersects_bounds(&viewport) || self.sampled_outside_viewport(*id)
            });
        }
    }

    /// Installs a painted alpha mask in the current save/restore scope.
    pub fn clip_alpha(&mut self, paints: Vec<AlphaMaskPaint>, feather: f32) {
        use crate::render_backend::alpha_mask::{Draw, MaskVertex, Paint};
        let Some(node) = &self.current_node else {
            return;
        };
        let owner = node.id;
        let parent = alpha_for_clip_stack(&self.clip_stack);
        let mut hash = DefaultHasher::new();
        self.render_backend
            .alpha_masks
            .signature(parent)
            .hash(&mut hash);
        let transform = self.current_transform();
        let mut draws = Vec::new();
        let mut meshes = Vec::new();
        // Retain only geometry still used by this mask. Paint/order/transform
        // edits reuse local tessellation; removed layers release their entries.
        let mut previous_geometry = self.alpha_geometry.remove(&owner).unwrap_or_default();
        let mut next_geometry = HashMap::new();
        for source in paints {
            if let Some((id, opacity)) = source.composition {
                id.hash(&mut hash);
                opacity.to_bits().hash(&mut hash);
            }
            fn append(
                out: &mut Vec<Paint>,
                meshes: &mut Vec<crate::render_backend::mesh_paint::MeshInput>,
                fill: Fill,
                opacity: f32,
            ) {
                let mut paint = Paint::default();
                paint.params[1] = opacity;
                match fill {
                    Fill::Mesh {
                        rows,
                        pos,
                        main_axis,
                        off_axis,
                    } => {
                        let input = crate::render_backend::mesh_paint::MeshInput::new(
                            rows,
                            [main_axis.to_array(), off_axis.to_array()],
                        );
                        paint.params[0] = meshes.len() as f32;
                        paint.params[3] = 2.0;
                        paint.axis = [pos.x, pos.y, main_axis.x, main_axis.y];
                        paint.off_axis = [off_axis.x, off_axis.y, 0.0, 0.0];
                        paint.stops[0] = input.domain;
                        meshes.push(input);
                    }
                    Fill::Blend(terms) => {
                        for (fill, weight) in terms {
                            append(out, meshes, fill, opacity * weight);
                        }
                        return;
                    }
                    Fill::Solid(color) => paint.params[0] = color.rgba[3],
                    Fill::Gradient {
                        gradient_type,
                        pos,
                        main_axis,
                        off_axis,
                        stops,
                    } => {
                        paint.axis = [pos.x, pos.y, main_axis.x, main_axis.y];
                        paint.off_axis = [off_axis.x, off_axis.y, 0.0, 0.0];
                        paint.params[2] = stops.len().min(8) as f32;
                        if let GradientType::Radial { focal_point } = gradient_type {
                            paint.params[3] = 1.0;
                            paint.off_axis[2] = focal_point.x;
                            paint.off_axis[3] = focal_point.y;
                        }
                        for (slot, stop) in paint.stops.iter_mut().zip(stops.iter()) {
                            *slot = [stop.stop, stop.color.rgba[3], 0.0, 0.0];
                        }
                    }
                }
                out.push(paint);
            }
            let mut paints = Vec::new();
            hash_fill_bits(&source.fill, &mut hash);
            append(&mut paints, &mut meshes, source.fill, source.opacity);
            paints.len().hash(&mut hash);
            bytemuck::cast_slice::<_, u8>(&paints).hash(&mut hash);
            let key = (
                hash_vector_path(&source.path, PendingVectorOpKind::Fill, PathSmoothing::None),
                self.tolerance.to_bits(),
            );
            let geometry = if let Some(geometry) = next_geometry
                .get(&key)
                .cloned()
                .or_else(|| previous_geometry.remove(&key))
            {
                self.resource_churn_stats.vector_geometry_cache_hits += 1;
                geometry
            } else {
                let mut geometry: VertexBuffers<[f32; 2], u32> = VertexBuffers::new();
                let mut builder =
                    BuffersBuilder::new(&mut geometry, |v: FillVertex| v.position().to_array());
                if let Err(error) = FillTessellator::new().tessellate_path(
                    &source.path,
                    &FillOptions::default()
                        .with_tolerance(self.tolerance)
                        .with_fill_rule(FillRule::NonZero),
                    &mut builder,
                ) {
                    log::error!("alpha mask tessellation failed: {error:?}");
                }
                self.resource_churn_stats.vector_geometry_cache_misses += 1;
                self.resource_churn_stats.tessellated_vertices += geometry.vertices.len() as u64;
                self.resource_churn_stats.tessellated_indices += geometry.indices.len() as u64;
                Rc::new(geometry)
            };
            next_geometry.insert(key, Rc::clone(&geometry));
            let mapping = source.transform.then(&transform);
            let vertices = geometry
                .vertices
                .iter()
                .map(|v| {
                    if let Some(projection) = self.projection {
                        let plane = projection.pre_affine(kurbo_affine(source.transform));
                        let h = plane.matrix().transform_homogeneous([
                            v[0] as f64,
                            v[1] as f64,
                            0.,
                            1.,
                        ]);
                        MaskVertex {
                            position: [h[0] as f32, h[1] as f32, 0., h[3] as f32],
                            paint: source
                                .transform
                                .transform_point(point(v[0], v[1]))
                                .to_array(),
                            camera_clip: if plane.clips_depth() {
                                plane.camera_clip_rows().map(|r| {
                                    (r[0] * v[0] as f64 + r[1] * v[1] as f64 + r[2]) as f32
                                })
                            } else {
                                [0.5, 1.]
                            },
                        }
                    } else {
                        MaskVertex::affine(mapping.transform_point(point(v[0], v[1])).to_array())
                    }
                })
                .collect::<Vec<_>>();
            bytemuck::cast_slice::<_, u8>(&vertices).hash(&mut hash);
            geometry.indices.hash(&mut hash);
            draws.push(Draw {
                composition: source.composition,
                vertices,
                indices: geometry.indices.clone(),
                paints,
            });
        }
        self.alpha_geometry.insert(owner, next_geometry);
        feather.to_bits().hash(&mut hash);
        for value in self
            .render_backend
            .globals
            .resolution
            .into_iter()
            .chain(self.render_backend.globals.dpr)
        {
            value.to_bits().hash(&mut hash);
        }
        self.render_backend.render_alpha_mask(
            owner,
            hash.finish(),
            &draws,
            feather,
            parent,
            &meshes,
            &mut self.resource_churn_stats,
        );
        self.clip_stack.push(ClipReference::Alpha { owner });
        self.scene_dirty = true;
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.scene_dirty = true;
        self.render_backend.resize(width as u32, height as u32);
    }

    pub fn resize_surface(&mut self, width: f32, height: f32) {
        self.scene_dirty = true;
        self.render_backend
            .resize_surface(width.round() as u32, height.round() as u32);
    }

    /// Current physical backing dimensions after device-limit clamping.
    /// Unlike [`Self::size`], this does not change with the logical viewport or DPR uniforms.
    pub fn surface_size(&self) -> (u32, u32) {
        self.render_backend.surface_size()
    }

    pub fn set_viewport(&mut self, width: f32, height: f32, dpr: [f32; 2]) {
        self.scene_dirty = true;
        self.render_backend.set_viewport(width, height, dpr);
    }

    pub fn max_surface_dimension(&self) -> u32 {
        self.render_backend.max_surface_dimension()
    }

    /// Whether a spare redraw would submit a complete changed scene.
    #[doc(hidden)]
    pub fn pending_repaint(&self) -> bool {
        self.scene_dirty && !self.has_open_recording()
    }

    /// A previously submitted clear can have new retained content waiting
    /// for its first nonempty submission.
    #[doc(hidden)]
    pub fn pending_after_clear(&self) -> bool {
        self.render_backend.last_output_clear && self.pending_repaint() && !self.scene.is_empty()
    }

    /// A decoded image has a new local binding that hasn't reached a flush yet.
    #[doc(hidden)]
    pub fn pending_image_repaint(&self) -> bool {
        self.pending_repaint()
            && self.scene.values().any(|node| {
                let RetainedNode::Image(image) = node else {
                    return false;
                };
                self.cached_images
                    .get(&image.draw.resource.image_key)
                    .is_some_and(|entry| entry.unsubmitted)
            })
    }

    pub fn scene_len(&self) -> usize {
        self.scene.len()
    }

    /// Collect moved nodes whose previous drawing still belongs to this physical surface.
    #[cfg(feature = "3d")]
    pub fn collect_retained_nodes(&self, moved: &HashSet<u32>, previous: &mut HashSet<u32>) {
        if moved.len() < self.scene.len() {
            previous.extend(
                moved
                    .iter()
                    .filter(|id| self.scene.contains_key(id))
                    .copied(),
            );
        } else {
            previous.extend(self.scene.keys().filter(|id| moved.contains(id)).copied());
        }
    }

    pub fn visible_node_count(&self) -> usize {
        // Resource uploads are per physical surface. Skip nodes outside this tile's viewport so a
        // seam-crossing tile does not eagerly allocate buffers for the entire logical layer.
        let viewport_bounds = self.viewport_bounds();
        self.scene
            .iter()
            .filter(|(id, node)| {
                !self.source_nodes.contains_key(id) && node.intersects_bounds(&viewport_bounds)
            })
            .count()
    }

    pub fn size(&self) -> (f32, f32) {
        let res = &self.render_backend.globals.resolution;
        (res[0], res[1])
    }

    /// True until the next GPU submission records a requested screenshot.
    pub fn needs_screenshot_submission(&self) -> bool {
        self.render_backend.needs_screenshot_submission()
    }

    pub fn request_screenshot_capture(&mut self, request_id: u32) {
        self.scene_dirty = true;
        self.render_backend.request_screenshot_capture(request_id);
    }

    pub fn take_screenshot_capture(&mut self, request_id: u32) -> Option<CapturedFrame> {
        self.render_backend.take_screenshot_capture(request_id)
    }

    /// Set the current draw's unprojected frame without changing retained path geometry.
    #[cfg(feature = "3d")]
    pub fn set_node_lighting_surface(
        &mut self,
        node_id: u32,
        surface: Option<pax_runtime_api::LightingSurface>,
    ) {
        if let Some(node) = &mut self.current_node {
            if node.id == node_id {
                node.lighting_surface = surface;
            }
        }
    }

    /// Begins recording a retained drawing. Editing a detached drawing outside its
    /// capture updates it in place. Remove the ID before reusing it for ordinary paint.
    pub fn begin_node(&mut self, node_id: u32, mut z_index: i32, light_mask: u32) -> bool {
        if let Some(recording) = self.source_recordings.last_mut() {
            // Moving an ordinary retained draw into a source removes its former ink.
            if self.scene.contains_key(&node_id) && !self.source_nodes.contains_key(&node_id) {
                self.scene_dirty = true;
            }
            z_index = recording.nodes.len() as i32;
            if recording.nodes.insert(node_id) {
                *self.source_nodes.entry(node_id).or_default() += 1;
            }
        }
        self.current_node = Some(PendingNode {
            id: node_id,
            z_index,
            light_mask,
            #[cfg(feature = "3d")]
            lighting_surface: None,
            owned_clip_keys: Vec::new(),
            kind: PendingNodeKind::Empty,
        });
        true
    }

    // A filter or feathered mask can sample ink outside the tile. Multiple
    // filters can share a child even after its most recent owner is removed.
    fn sampled_outside_viewport(&self, id: u32) -> bool {
        if self.source_nodes.contains_key(&id) {
            return true;
        }
        #[cfg(feature = "shaders")]
        if self.has_backdrop_consumer(id)
            || self
                .effect_captures
                .values()
                .any(|capture| capture.sampled_children().contains(&id))
        {
            return true;
        }
        false
    }

    pub fn end_node(&mut self, node_id: u32) -> bool {
        let Some(pending_node) = self.current_node.take() else {
            return true;
        };
        if pending_node.id != node_id {
            return false;
        }

        let pending_z_index = pending_node.z_index;
        let pending_owned_clip_keys = pending_node.owned_clip_keys.clone();
        let pending_clip_count = pending_owned_clip_keys.len();
        let previous_owned_clip_keys = self
            .clip_owner_keys
            .get(&node_id)
            .cloned()
            .unwrap_or_default();

        let previous = self.scene.remove(&node_id);
        self.lighting_dependencies = None;
        let prev_z = previous.as_ref().map(|node| node.z_index());
        let previous_source_bounds = match (&previous, &pending_node.kind) {
            (Some(RetainedNode::Vector(old)), _) => Some(old.bounds),
            // Retiring an image key needs a flush to release its binding, even
            // when the replacement is already bound and both draws are culled.
            #[cfg(feature = "shaders")]
            (Some(RetainedNode::Image(old)), PendingNodeKind::Image(next)) => next
                .draw
                .as_ref()
                .is_none_or(|draw| draw.resource.image_key == old.draw.resource.image_key)
                .then_some(old.bounds),
            _ => None,
        };

        let updated = match pending_node.kind {
            #[cfg(feature = "3d")]
            PendingNodeKind::Solid(mut solid) => {
                if let Some(RetainedNode::Vector(old)) = previous.as_ref() {
                    self.transform_arena.release_keys(&old.transform_keys);
                }
                if let Some(RetainedNode::Solid(old)) = previous {
                    let reuse = if solid::CPU_EXTRUSION {
                        Rc::ptr_eq(&old.pose.mesh,&solid.pose.mesh)
                    } else {
                        Rc::ptr_eq(old.pose.mesh.topology(), solid.pose.mesh.topology())
                    };
                    if reuse {
                        solid.resource = old.resource;
                    }
                }
                Some(RetainedNode::Solid(solid))
            }
            PendingNodeKind::Empty => {
                if let Some(RetainedNode::Vector(existing)) = previous.as_ref() {
                    self.transform_arena.release_keys(&existing.transform_keys);
                }
                None
            }
            PendingNodeKind::Vector(mut buffers) => {
                let lighting_dependencies = LightingDependencies::from_ops(&buffers.ops);
                let (bounds, _spatial_coverage) = compute_vector_node_extent(&buffers.ops);
                #[cfg(feature = "3d")]
                let projected_depth_range = opaque_depth::projected_depth_range(&buffers.ops);
                if self.work_observer.is_some() {
                    let operation = if buffers.reused_local_op {
                        "vector program replay"
                    } else {
                        "vector record"
                    };
                    self.observe_work(Some(node_id), operation, 1, 0);
                    if !matches!(previous, Some(RetainedNode::Vector(_))) {
                        self.observe_work(Some(node_id), "vector new occurrence", 1, 0);
                    }
                    if !boxes_intersect(&bounds, &self.viewport_bounds()) {
                        self.observe_work(Some(node_id), "vector record outside surface", 1, 0);
                    }
                }
                let (geometry_signatures, fill_signature, primitive_signature) = match &previous {
                    Some(RetainedNode::Vector(v)) if buffers.reused_local_op => (
                        v.geometry_signatures.clone(),
                        v.fill_signature,
                        v.primitive_signature,
                    ),
                    _ => (
                        buffers
                            .ops
                            .iter()
                            .map(|op| op.geometry_signature)
                            .collect::<Vec<_>>(),
                        hash_vector_fills(&buffers.ops),
                        hash_vector_primitives(&buffers.ops),
                    ),
                };
                let transform_signature = hash_vector_transforms(&buffers.ops);
                let (local_transforms, mut layout) = build_local_transform_table(&buffers.ops);
                let (transform_keys, transform_ids) =
                    self.transform_arena.sync_node(node_id, &local_transforms);
                transform_ids.hash(&mut layout);
                let transform_layout_signature = layout.finish();
                let resource_key = VectorResourceKey {
                    tolerance_bits: self.tolerance.to_bits(),
                    geometry_signatures: geometry_signatures.clone(),
                    fill_signature,
                    primitive_signature,
                    transform_layout_signature,
                };

                match previous {
                    Some(RetainedNode::Vector(mut existing)) => {
                        if existing.transform_keys.len() > transform_keys.len() {
                            self.transform_arena
                                .release_keys(&existing.transform_keys[transform_keys.len()..]);
                        }
                        let reuse_geometry = existing.geometry_signatures == geometry_signatures;
                        let geometry_changed = !reuse_geometry;
                        let fill_changed = existing.fill_signature != fill_signature;
                        let primitive_changed = existing.primitive_signature != primitive_signature;
                        let transform_changed = existing.transform_signature != transform_signature;
                        let transform_layout_changed =
                            existing.transform_layout_signature != transform_layout_signature;
                        if self.work_observer.is_some() {
                            for (changed, name) in [
                                (geometry_changed, "vector geometry changed"),
                                (fill_changed, "vector paint changed"),
                                (primitive_changed, "vector primitive changed"),
                                (transform_changed, "vector transform changed"),
                                (
                                    !(geometry_changed
                                        || fill_changed
                                        || primitive_changed
                                        || transform_changed),
                                    "vector unchanged",
                                ),
                            ] {
                                if changed {
                                    self.observe_work(Some(node_id), name, 1, 0);
                                }
                            }
                        }

                        let placement_only = transform_changed
                            && !geometry_changed
                            && !fill_changed
                            && !primitive_changed
                            && !transform_layout_changed;
                        if placement_only {
                            existing.buffers.transforms = local_transforms;
                            self.observe_work(Some(node_id), "vector placement update", 1, 0);
                        } else if geometry_changed
                            || fill_changed
                            || primitive_changed
                            || transform_changed
                        {
                            rebuild_vector_buffers(
                                self.tolerance,
                                &buffers.ops,
                                &mut existing.buffers,
                                reuse_geometry,
                                !fill_changed,
                                &self.vector_geometry_cache,
                                &mut self.resource_churn_stats,
                            );
                        }

                        if geometry_changed
                            || fill_changed
                            || primitive_changed
                            || transform_layout_changed
                        {
                            existing.retained_primitives = build_retained_primitives(
                                &existing.buffers.primitives,
                                &transform_ids,
                            );
                        }

                        existing.transform_keys = transform_keys;
                        existing.lighting_dependencies = lighting_dependencies;
                        existing.clip_stack = buffers.clip_stack;
                        existing.z_index = pending_z_index;
                        existing.resource_dirty.geometry |= geometry_changed;
                        existing.resource_dirty.primitives |= geometry_changed
                            || fill_changed
                            || primitive_changed
                            || transform_layout_changed;
                        existing.resource_dirty.transforms = false;
                        existing.resource_dirty.fill |= fill_changed;
                        existing.geometry_signatures = geometry_signatures;
                        existing.fill_signature = fill_signature;
                        existing.primitive_signature = primitive_signature;
                        existing.transform_signature = transform_signature;
                        existing.transform_layout_signature = transform_layout_signature;
                        existing.resource_key = resource_key;
                        existing.local_op = buffers.local_key.zip(buffers.ops.pop());
                        existing.bounds = bounds;
                        #[cfg(feature = "3d")]
                        {
                            existing.spatial_coverage = _spatial_coverage;
                            existing.projected_depth_range = projected_depth_range;
                        }
                        Some(RetainedNode::Vector(existing))
                    }
                    Some(_) => {
                        let mut buffers_out = new_cpu_buffers();
                        rebuild_vector_buffers(
                            self.tolerance,
                            &buffers.ops,
                            &mut buffers_out,
                            false,
                            false,
                            &self.vector_geometry_cache,
                            &mut self.resource_churn_stats,
                        );
                        let retained_primitives =
                            build_retained_primitives(&buffers_out.primitives, &transform_ids);
                        Some(RetainedNode::Vector(RetainedVectorNode {
                            local_op: buffers.local_key.zip(buffers.ops.pop()),
                            lighting_dependencies,
                            mesh_page: None,
                            resource: None,
                            buffers: buffers_out,
                            retained_primitives,
                            transform_keys,
                            clip_stack: buffers.clip_stack,
                            z_index: pending_z_index,
                            bounds,
                            #[cfg(feature = "3d")]
                            spatial_coverage: _spatial_coverage,
                            #[cfg(feature = "3d")]
                            projected_depth_range,
                            resource_dirty: VectorResourceDirty {
                                geometry: true,
                                primitives: true,
                                transforms: false,
                                fill: true,
                            },
                            geometry_signatures,
                            fill_signature,
                            primitive_signature,
                            transform_signature,
                            transform_layout_signature,
                            resource_key,
                            active_resource_key: None,
                        }))
                    }
                    None => {
                        let mut buffers_out = new_cpu_buffers();
                        rebuild_vector_buffers(
                            self.tolerance,
                            &buffers.ops,
                            &mut buffers_out,
                            false,
                            false,
                            &self.vector_geometry_cache,
                            &mut self.resource_churn_stats,
                        );
                        let retained_primitives =
                            build_retained_primitives(&buffers_out.primitives, &transform_ids);
                        let node = RetainedVectorNode {
                            local_op: buffers.local_key.zip(buffers.ops.pop()),
                            lighting_dependencies,
                            mesh_page: None,
                            resource: None,
                            buffers: buffers_out,
                            retained_primitives,
                            transform_keys,
                            clip_stack: buffers.clip_stack,
                            z_index: pending_z_index,
                            bounds,
                            #[cfg(feature = "3d")]
                            spatial_coverage: _spatial_coverage,
                            #[cfg(feature = "3d")]
                            projected_depth_range,
                            resource_dirty: VectorResourceDirty {
                                geometry: true,
                                primitives: true,
                                transforms: false,
                                fill: true,
                            },
                            geometry_signatures,
                            fill_signature,
                            primitive_signature,
                            transform_signature,
                            transform_layout_signature,
                            resource_key,
                            active_resource_key: None,
                        };
                        #[cfg(feature = "shaders")]
                        if self.effect_recordings.len() == 1 {
                            self.note_new_effect_source(node_id, &node);
                        }
                        Some(RetainedNode::Vector(node))
                    }
                }
            }
            PendingNodeKind::Image(image_node) => {
                if let Some(RetainedNode::Vector(existing)) = previous.as_ref() {
                    self.transform_arena.release_keys(&existing.transform_keys);
                }
                let draw = image_node.draw.unwrap_or_else(|| match previous {
                    Some(RetainedNode::Image(node)) => node.draw,
                    _ => unreachable!("unchanged image retains its draw resource"),
                });
                Some(RetainedNode::Image(RetainedImageNode {
                    signature: image_node.signature,
                    draw,
                    clip_stack: image_node.clip_stack,
                    z_index: pending_z_index,
                    bounds: image_node.bounds,
                }))
            }
        };

        if previous_owned_clip_keys.len() > pending_clip_count {
            self.clip_arena
                .release_keys(&previous_owned_clip_keys[pending_clip_count..]);
        }
        if pending_owned_clip_keys.is_empty() {
            self.clip_owner_keys.remove(&node_id);
        } else {
            self.clip_owner_keys
                .insert(node_id, pending_owned_clip_keys.clone());
        }

        match updated {
            Some(node) => {
                // Keep the latest vector for a later reveal. It cannot change
                // this tile if both placements miss it and no other drawing
                // samples it. Stencils can still affect visible siblings.
                let needs_redraw = self.scene_dirty
                    || !previous_owned_clip_keys.is_empty()
                    || pending_clip_count != 0
                    || match (&node, previous_source_bounds) {
                        (RetainedNode::Vector(new), Some(old)) => {
                            #[cfg(feature = "shaders")]
                            let culled_source =
                                self.culled_effect_contains_source(node_id, old, new.bounds);
                            #[cfg(not(feature = "shaders"))]
                            let culled_source = false;
                            let viewport = self.viewport_bounds();
                            !culled_source
                                && (boxes_intersect(&old, &viewport)
                                    || boxes_intersect(&new.bounds, &viewport)
                                    || self.sampled_outside_viewport(node_id))
                        }
                        #[cfg(feature = "shaders")]
                        (RetainedNode::Image(new), Some(old)) => {
                            !self.culled_effect_contains_source(node_id, old, new.bounds)
                        }
                        #[cfg(feature = "shaders")]
                        (RetainedNode::Vector(_), None) => {
                            prev_z.is_some() || !self.defers_effect_source_damage(node_id)
                        }
                        _ => true,
                    };
                self.scene.insert(node_id, node);
                if prev_z != Some(pending_z_index) {
                    self.order_dirty = true;
                }
                if needs_redraw {
                    if previous_owned_clip_keys.is_empty() && pending_clip_count == 0 {
                        self.note_node_paint_damage(node_id);
                    } else {
                        self.scene_dirty = true;
                    }
                }
            }
            None => {
                if prev_z.is_some() {
                    self.order_dirty = true;
                    self.scene_dirty = true;
                }
            }
        }
        true
    }

    /// Apply a complete order batch without replacing retained geometry or images.
    /// Returns whether the relative order of retained draws actually changed.
    pub fn update_node_orders(&mut self, orders: &[(u32, i32)]) -> bool {
        let mut before: Vec<_> = self
            .scene
            .iter()
            .map(|(&id, node)| (node.z_index(), id))
            .collect();
        before.sort_unstable();
        let mut changed = false;
        for &(id, z) in orders {
            // Mask sources have a private recording order, independent of the
            // owner's position in the main scene.
            if self.source_nodes.contains_key(&id) {
                continue;
            }
            if let Some(node) = self.scene.get_mut(&id) {
                if node.z_index() != z {
                    node.set_z_index(z);
                    changed = true;
                }
            }
        }
        if !changed {
            return false;
        }
        let mut after: Vec<_> = self
            .scene
            .iter()
            .map(|(&id, node)| (node.z_index(), id))
            .collect();
        after.sort_unstable();
        let reordered = before
            .iter()
            .map(|(_, id)| id)
            .ne(after.iter().map(|(_, id)| id));
        self.sorted_nodes = after;
        self.order_dirty = false;
        self.scene_dirty |= reordered;
        reordered
    }

    /// Removes the drawing and every detached capture's reference to this ID.
    pub fn remove_node(&mut self, node_id: u32) -> bool {
        #[cfg(not(feature = "shaders"))]
        let dirty_output = true;
        #[cfg(feature = "shaders")]
        let dirty_output = self.scene_dirty || !self.culled_leaf_effect(node_id);
        self.remove_retained_node(node_id, dirty_output)
    }

    fn remove_retained_node(&mut self, node_id: u32, dirty_output: bool) -> bool {
        #[cfg(feature = "shaders")]
        {
            self.effect_captures.remove(&node_id);
            self.effect_nodes
                .retain(|child, owner| *child != node_id && *owner != node_id);
        }
        self.forget_source_memberships(node_id);
        self.opacity_scopes.remove(&node_id);
        #[cfg(feature = "3d")]
        {
            self.depth_planes.remove(&node_id);
            self.spatial.opaque_depth.remove(&node_id);
            for composition in self.capture_scenes.values_mut() {
                composition.opaque_depth.remove(&node_id);
            }
            self.coverage_nodes.remove(&node_id);
            if let Some(chart) = &self.coverage_chart {
                chart.remove_node(node_id);
            }
        }
        let mut removed = false;
        if let Some(node) = self.scene.remove(&node_id) {
            self.lighting_dependencies = None;
            if let RetainedNode::Vector(node) = &node {
                self.transform_arena.release_keys(&node.transform_keys);
            }
            removed = true;
        }
        if let Some(owned_clip_keys) = self.clip_owner_keys.remove(&node_id) {
            self.clip_arena.release_keys(&owned_clip_keys);
            removed = true;
        }
        if removed {
            self.order_dirty = true;
            self.scene_dirty |= dirty_output;
        }
        removed
    }

    /// Replay a node-local fill/stroke program under the current placement.
    /// The caller owns the revision and must change it when any local command
    /// changes. The callback must emit a solid-color fill or stroke at the
    /// existing transform, projection and clip, without changing renderer state.
    pub fn draw_local_paint(&mut self, revision: u64, opacity: f64, draw: impl FnOnce(&mut Self)) {
        let transform = self.current_transform();
        let Some(node) = self
            .current_node
            .as_mut()
            .filter(|n| matches!(n.kind, PendingNodeKind::Empty))
        else {
            draw(self);
            return;
        };
        let key = (revision, opacity.to_bits(), node.light_mask);
        if let Some(RetainedNode::Vector(existing)) = self.scene.get_mut(&node.id) {
            if existing
                .local_op
                .as_ref()
                .is_some_and(|(old, _)| *old == key)
            {
                let (_, mut op) = existing.local_op.take().unwrap();
                op.transform = transform;
                op.projection = self.projection;
                #[cfg(feature = "3d")]
                {
                    op.lighting_surface = node.lighting_surface;
                }
                node.kind = PendingNodeKind::Vector(PendingVectorNode {
                    ops: vec![op],
                    clip_stack: self.clip_stack.clone(),
                    local_key: Some(key),
                    reused_local_op: true,
                });
                return;
            }
        }
        draw(self);
        if let Some(PendingNode {
            kind: PendingNodeKind::Vector(v),
            ..
        }) = &mut self.current_node
        {
            if matches!(v.ops.as_slice(), [op] if matches!(op.fill, Fill::Solid(_))) {
                v.local_key = Some(key);
            }
        }
    }

    fn ensure_vector_node(&mut self) -> Option<&mut PendingNode> {
        let current_node = self.current_node.as_mut()?;
        if matches!(current_node.kind, PendingNodeKind::Empty) {
            current_node.kind = PendingNodeKind::Vector(PendingVectorNode {
                ops: Vec::new(),
                local_key: None,
                reused_local_op: false,
                clip_stack: self.clip_stack.clone(),
            });
        }
        if let PendingNodeKind::Vector(v) = &mut current_node.kind {
            // An additional operation makes the previous program a prefix.
            v.local_key = None;
            v.reused_local_op = false;
        }
        Some(current_node)
    }

    fn should_use_vector_scene_batch(&self) -> bool {
        // A retained mesh draw binds its own page, including every crossfade endpoint.
        // The concatenating fast path has one binding for the entire scene; use the
        // ordinary ordered retained draws whenever pages are present.
        #[cfg(feature = "3d")]
        if !self.depth_planes.is_empty() {
            return false;
        }
        self.source_captures.is_empty()
            && self.scene.values().all(|node| !matches!(node, RetainedNode::Vector(node) if !node.buffers.mesh_paints.is_empty()))
            && self.opacity_scopes.is_empty()
            && self.scene.len() >= 64
            && self
                .scene
                .values()
                .all(|node| matches!(node, RetainedNode::Vector(_)))
    }

    fn ensure_vector_resources_for_immediate_scene(&mut self) {
        // Vector-scene batching has the same per-tile duplication pressure as the immediate path,
        // so apply the same viewport cull before appending geometry.
        let node_ids: Vec<u32> = self
            .sorted_nodes
            .iter()
            .map(|(_, node_id)| *node_id)
            .collect();
        self.ensure_vector_resources_for_nodes(&node_ids);
    }

    fn ensure_vector_resources_for_nodes(&mut self, node_ids: &[u32]) {
        let viewport_bounds = self.viewport_bounds();
        for &node_id in node_ids {
            let Some(retained_node) = self.scene.remove(&node_id) else {
                continue;
            };
            let RetainedNode::Vector(mut node) = retained_node else {
                self.scene.insert(node_id, retained_node);
                continue;
            };
            if !boxes_intersect(&node.bounds, &viewport_bounds) {
                self.scene.insert(node_id, RetainedNode::Vector(node));
                continue;
            }
            self.render_backend.prepare_mesh_page(
                &mut node.mesh_page,
                &node.buffers.mesh_paints,
                &mut self.resource_churn_stats,
            );
            if !node.resource_dirty.any() && node.resource.is_some() {
                node.resource.as_mut().unwrap().mesh_bind_group =
                    node.mesh_page.as_ref().map(|page| page.bind_group.clone());
                self.scene.insert(node_id, RetainedNode::Vector(node));
                continue;
            }

            self.ensure_vector_resource_for_node(&mut node);
            node.resource.as_mut().unwrap().mesh_bind_group =
                node.mesh_page.as_ref().map(|page| page.bind_group.clone());
            self.scene.insert(node_id, RetainedNode::Vector(node));
        }
    }

    fn ensure_vector_resource_for_node(&mut self, node: &mut RetainedVectorNode) {
        let resource_key = node.resource_key.clone();
        if node.resource.is_some() && node.active_resource_key.as_ref() == Some(&resource_key) {
            node.resource_dirty = VectorResourceDirty::default();
            return;
        }

        if let (Some(old_key), Some(resource)) =
            (node.active_resource_key.clone(), node.resource.as_mut())
        {
            let removed_cache_entry = if Rc::strong_count(resource.shared()) == 2 {
                self.vector_resource_cache
                    .borrow_mut()
                    .remove_if_same(&old_key, resource.shared())
            } else {
                None
            };
            if let Some(allocation_bytes) = removed_cache_entry {
                self.resource_churn_stats.vector_resource_updates += 1;
                if let Some(upload_bytes) = self.render_backend.update_vector_resource(
                    resource,
                    &mut node.buffers,
                    &node.retained_primitives,
                    node.resource_dirty,
                ) {
                    self.resource_churn_stats.vector_resource_update_bytes += upload_bytes;
                    let cache_stats = self.vector_resource_cache.borrow_mut().insert(
                        resource_key.clone(),
                        Rc::clone(resource.shared()),
                        allocation_bytes as u64,
                    );
                    self.merge_vector_resource_cache_stats(cache_stats);
                    node.active_resource_key = Some(resource_key);
                    node.resource_dirty = VectorResourceDirty::default();
                    return;
                }
            }
            self.resource_churn_stats.vector_resource_recreates += 1;
        }

        let (cached_resource, cache_bytes) = {
            let mut cache = self.vector_resource_cache.borrow_mut();
            let cached_resource = cache.get(&resource_key);
            (cached_resource, cache.current_bytes())
        };
        if let Some(shared_resource) = cached_resource {
            self.resource_churn_stats.vector_resource_cache_hits += 1;
            self.resource_churn_stats.vector_resource_cache_bytes = self
                .resource_churn_stats
                .vector_resource_cache_bytes
                .max(cache_bytes as u64);
            node.resource = Some(
                self.render_backend
                    .create_vector_resource_from_shared(shared_resource),
            );
            node.active_resource_key = Some(resource_key);
            node.resource_dirty = VectorResourceDirty::default();
            return;
        }

        self.resource_churn_stats.vector_resource_cache_misses += 1;
        self.resource_churn_stats.vector_resource_creates += 1;
        let (shared_resource, upload_bytes) = self
            .render_backend
            .create_shared_vector_resource(&mut node.buffers, &node.retained_primitives);
        self.resource_churn_stats.vector_resource_create_bytes += upload_bytes;
        let cache_stats = self.vector_resource_cache.borrow_mut().insert(
            resource_key.clone(),
            Rc::clone(&shared_resource),
            shared_resource.cache_budget_bytes(),
        );
        self.merge_vector_resource_cache_stats(cache_stats);
        node.resource = Some(
            self.render_backend
                .create_vector_resource_from_shared(shared_resource),
        );
        node.active_resource_key = Some(resource_key);
        node.resource_dirty = VectorResourceDirty::default();
    }

    fn merge_vector_resource_cache_stats(&mut self, stats: VectorResourceCacheStats) {
        self.resource_churn_stats.vector_resource_cache_evictions += stats.evicted_entries;
        self.resource_churn_stats.vector_resource_cache_bytes = self
            .resource_churn_stats
            .vector_resource_cache_bytes
            .max(stats.current_bytes as u64);
    }

    fn flush_vector_scene_batch(&mut self, defer_submit: bool) {
        // This path uploads batch-local transforms. Leave the scene arena dirty
        // until a later mixed/retained frame actually needs its GPU pages.
        self.clip_arena.flush_to_gpu(&mut self.render_backend);
        let viewport_bounds = self.viewport_bounds();
        let mut current_clip_stack: Vec<u32> = Vec::new();
        let mut current_batch_clip_stack: Option<Vec<ClipReference>> = None;
        let mut current_buffers = new_cpu_buffers();
        let mut current_segment_start: Option<usize> = None;
        let mut has_geometry = false;
        let mut segments = Vec::new();
        let mut batches = Vec::new();
        for (_, node_id) in &self.sorted_nodes {
            let Some(RetainedNode::Vector(node)) = self.scene.get(node_id) else {
                continue;
            };
            if !boxes_intersect(&node.bounds, &viewport_bounds) {
                continue;
            }

            if let Some(batch_clip_stack) = current_batch_clip_stack.as_ref() {
                if !clip_stacks_match(batch_clip_stack, &node.clip_stack) {
                    if has_geometry {
                        push_primitive_segment(
                            &mut segments,
                            &mut current_clip_stack,
                            batch_clip_stack,
                            &self.clip_arena,
                            current_segment_start.take().unwrap_or(0),
                            current_buffers.geometry.indices.len(),
                        );
                        has_geometry = false;
                    }
                    current_batch_clip_stack = Some(node.clip_stack.clone());
                }
            } else {
                current_batch_clip_stack = Some(node.clip_stack.clone());
            }

            // A clip change ends a segment, not the accumulated uniform batch.
            // Check all buffered geometry even when the current segment is empty.
            if !current_buffers.geometry.indices.is_empty()
                && would_exceed_batch_capacity(&current_buffers, &node.buffers)
            {
                if let Some(batch_clip_stack) = current_batch_clip_stack.as_ref() {
                    if has_geometry {
                        push_primitive_segment(
                            &mut segments,
                            &mut current_clip_stack,
                            batch_clip_stack,
                            &self.clip_arena,
                            current_segment_start.take().unwrap_or(0),
                            current_buffers.geometry.indices.len(),
                        );
                    }
                    push_primitive_batch(
                        &mut batches,
                        std::mem::replace(&mut current_buffers, new_cpu_buffers()),
                        std::mem::take(&mut segments),
                    );
                }
                current_batch_clip_stack = Some(node.clip_stack.clone());
            }

            if current_segment_start.is_none() {
                current_segment_start = Some(current_buffers.geometry.indices.len());
            }
            append_cpu_buffers(&mut current_buffers, &node.buffers);
            has_geometry = true;
        }

        if has_geometry {
            if let Some(batch_clip_stack) = current_batch_clip_stack.as_ref() {
                push_primitive_segment(
                    &mut segments,
                    &mut current_clip_stack,
                    batch_clip_stack,
                    &self.clip_arena,
                    current_segment_start.take().unwrap_or(0),
                    current_buffers.geometry.indices.len(),
                );
            }
        }
        push_primitive_batch(&mut batches, current_buffers, segments);
        if batches.is_empty() {
            self.render_backend.ensure_frame_cleared();
        } else {
            self.render_backend.render_primitive_batches(&mut batches);
        }

        #[cfg_attr(not(feature = "3d"), allow(unused_mut))]
        let mut active_clip_signatures =
            collect_active_clip_signatures(&self.scene, &self.clip_arena);
        #[cfg(feature = "3d")]
        for key in self.composition_clip_keys() {
            if let Some(id) = self.clip_arena.key_to_id.get(key) {
                active_clip_signatures.insert(self.clip_arena.entries[id].geometry_signature);
            }
        }
        self.render_backend
            .retain_stencil_resources(&active_clip_signatures);
        self.finish_backend_frame(defer_submit);
    }

    fn finish_backend_frame(&mut self, defer_submit: bool) {
        if defer_submit {
            self.render_backend.finish_frame();
        } else {
            self.render_backend.present();
        }
    }

    /// Detach encoded work together with the attachment leases needed to submit it.
    pub fn take_pending_command_buffers(&mut self) -> crate::render_backend::CommandBatch {
        self.render_backend.take_pending_command_buffers()
    }

    /// Append a complete retained tile after `flush_deferred`, returning whether it added work.
    /// Submit this batch in order before presenting the tiles. Each subsequent tile starts
    /// with a full clear and may reuse the preceding tile's working attachments.
    #[doc(hidden)]
    pub fn append_completed_tile(
        &mut self,
        batch: &mut crate::render_backend::CommandBatch,
    ) -> bool {
        let mut commands = self.take_pending_command_buffers();
        if commands.is_empty() {
            return false;
        }
        batch.append(&mut commands);
        if !self.scene_dirty && !self.has_open_recording() {
            self.render_backend.release_resolved_surface_samples();
        }
        true
    }

    /// Submit a batch from this GPU context, then release its retired attachments.
    pub fn submit_command_buffers(&self, command_buffers: crate::render_backend::CommandBatch) {
        self.render_backend.submit_command_buffers(command_buffers);
    }

    pub fn complete_submitted_work(&mut self) {
        self.render_backend.complete_submitted_work();
    }

    pub fn has_pending_submission_cleanup(&self) -> bool {
        self.render_backend.has_pending_submission_cleanup()
    }

    /// Revision of the last submitted root output, including an offscreen texture.
    /// A flush that reuses the retained output preserves its revision.
    pub fn output_revision(&self) -> u64 {
        self.render_backend.output_revision
    }

    pub fn present_deferred_frame(&mut self) {
        self.render_backend.present_queued_frame();
    }

    fn viewport_bounds(&self) -> Box2D {
        let (width, height) = self.size();
        Box2D {
            min: point(
                self.render_backend.globals.origin[0],
                self.render_backend.globals.origin[1],
            ),
            max: point(
                self.render_backend.globals.origin[0] + width.max(0.0),
                self.render_backend.globals.origin[1] + height.max(0.0),
            ),
        }
    }
}

struct SceneStateSave {
    transform_depth: usize,
    clip_depth: usize,
    projection: Option<pax_runtime_api::math::ProjectedPlane>,
}

struct PendingNode {
    id: u32,
    z_index: i32,
    light_mask: u32,
    #[cfg(feature = "3d")]
    lighting_surface: Option<pax_runtime_api::LightingSurface>,
    owned_clip_keys: Vec<ClipArenaKey>,
    kind: PendingNodeKind,
}

enum PendingNodeKind {
    #[cfg(feature = "3d")]
    Solid(RetainedSolid),
    Empty,
    Vector(PendingVectorNode),
    Image(PendingImageNode),
}

type LocalPaintKey = (u64, u64, u32);

struct PendingVectorNode {
    local_key: Option<LocalPaintKey>,
    reused_local_op: bool,
    ops: Vec<PendingVectorOp>,
    clip_stack: Vec<ClipReference>,
}

struct PendingVectorOp {
    path_bounds: Option<Box2D>,
    path: Path,
    fill: Fill,
    material: Material,
    light_mask: u32,
    #[cfg(feature = "3d")]
    lighting_surface: Option<pax_runtime_api::LightingSurface>,
    transform: Transform2D,
    projection: Option<pax_runtime_api::math::ProjectedPlane>,
    opacity: f32,
    kind: PendingVectorOpKind,
    geometry_signature: u64,
    draw_range: DrawRange,
    smoothing: PathSmoothing,
}

#[derive(Clone, Copy)]
enum PendingVectorOpKind {
    Fill,
    Stroke(f32, StrokeCap, StrokeJoin),
}

struct PendingImageNode {
    signature: u64,
    draw: Option<RetainedImageDraw>,
    clip_stack: Vec<ClipReference>,
    bounds: Box2D,
}

enum RetainedNode {
    #[cfg(feature = "3d")]
    Solid(RetainedSolid),
    #[cfg(feature = "shaders")]
    Effect(EffectNode),
    Vector(RetainedVectorNode),
    Image(RetainedImageNode),
}

impl RetainedNode {
    fn set_z_index(&mut self, z: i32) {
        match self {
            #[cfg(feature = "3d")]
            Self::Solid(node) => node.z_index = z,
            Self::Vector(node) => node.z_index = z,
            Self::Image(node) => node.z_index = z,
            #[cfg(feature = "shaders")]
            Self::Effect(node) => node.z_index = z,
        }
    }

    fn z_index(&self) -> i32 {
        match self {
            #[cfg(feature = "3d")]
            RetainedNode::Solid(node) => node.z_index,
            RetainedNode::Vector(node) => node.z_index,
            RetainedNode::Image(node) => node.z_index,
            #[cfg(feature = "shaders")]
            RetainedNode::Effect(node) => node.z_index,
        }
    }

    fn clip_stack(&self) -> &[ClipReference] {
        match self {
            #[cfg(feature = "3d")]
            RetainedNode::Solid(node) => &node.clip_stack,
            RetainedNode::Vector(node) => &node.clip_stack,
            RetainedNode::Image(node) => &node.clip_stack,
            #[cfg(feature = "shaders")]
            RetainedNode::Effect(node) => &node.clip_stack,
        }
    }

    fn intersects_bounds(&self, viewport_bounds: &Box2D) -> bool {
        match self {
            #[cfg(feature = "3d")]
            RetainedNode::Solid(node) => boxes_intersect(&node.bounds, viewport_bounds),
            RetainedNode::Vector(node) => boxes_intersect(&node.bounds, viewport_bounds),
            RetainedNode::Image(node) => boxes_intersect(&node.bounds, viewport_bounds),
            #[cfg(feature = "shaders")]
            RetainedNode::Effect(node) => boxes_intersect(&node.bounds, viewport_bounds),
        }
    }
}

struct RetainedVectorNode {
    local_op: Option<(LocalPaintKey, PendingVectorOp)>,
    lighting_dependencies: LightingDependencies,
    mesh_page: Option<Rc<crate::render_backend::mesh_paint::PaintPage>>,
    resource: Option<RetainedVectorResource>,
    buffers: CpuBuffers,
    retained_primitives: Vec<GpuPrimitive>,
    transform_keys: Vec<TransformArenaKey>,
    clip_stack: Vec<ClipReference>,
    z_index: i32,
    bounds: Box2D,
    #[cfg(feature = "3d")]
    spatial_coverage: Vec<[f64; 2]>,
    #[cfg(feature = "3d")]
    projected_depth_range: Option<[f64; 2]>,
    resource_dirty: VectorResourceDirty,
    geometry_signatures: Vec<u64>,
    fill_signature: u64,
    primitive_signature: u64,
    transform_signature: u64,
    transform_layout_signature: u64,
    resource_key: VectorResourceKey,
    active_resource_key: Option<VectorResourceKey>,
}

struct RetainedImageNode {
    signature: u64,
    draw: RetainedImageDraw,
    clip_stack: Vec<ClipReference>,
    z_index: i32,
    bounds: Box2D,
}

fn new_cpu_buffers() -> CpuBuffers {
    CpuBuffers {
        geometry: VertexBuffers::new(),
        primitives: Vec::new(),
        colors: Vec::new(),
        gradients: Vec::new(),
        mesh_paints: Vec::new(),
        materials: Vec::new(),
        transforms: vec![GpuTransform::default()],
    }
}

fn build_retained_primitives(
    local_primitives: &[GpuPrimitive],
    transform_ids: &[u32],
) -> Vec<GpuPrimitive> {
    local_primitives
        .iter()
        .map(|primitive| GpuPrimitive {
            transform_id: transform_ids
                .get(primitive.transform_id as usize)
                .copied()
                .unwrap_or(0),
            ..*primitive
        })
        .collect()
}

fn record_retained_batch_stats(stats: &mut ResourceChurnStats, draws: &[RetainedDraw<'_>]) {
    if draws.is_empty() {
        return;
    }
    stats.retained_draw_batches += 1;
    stats.retained_draws += draws.len() as u64;
    for draw in draws {
        match draw {
            RetainedDraw::Vector(resource) if resource.is_drawable() => {
                stats.retained_vector_draws += 1
            }
            RetainedDraw::Vector(_) => {}
            #[cfg(feature = "3d")]
            RetainedDraw::Solid(..) => {}
            #[cfg(feature = "3d")]
            RetainedDraw::OpaqueVector(resource, _) => {
                stats.retained_vector_draws += u64::from(resource.is_drawable());
            }
            #[cfg(feature = "shaders")]
            RetainedDraw::Effect(_) => {}
            RetainedDraw::Image { .. } => stats.retained_image_draws += 1,
        }
    }
}

fn op_gpu_transform(op: &PendingVectorOp) -> GpuTransform {
    let transform = GpuTransform {
        transform: op.transform.to_arrays(),
        opacity: op.opacity,
        ..GpuTransform::default()
    };
    #[cfg(feature = "3d")]
    let transform = op
        .projection
        .map_or(transform, |plane| {
            GpuTransform::projected(plane, op.opacity)
        })
        .with_lighting(op.lighting_surface);
    transform
}

fn build_local_transform_table(ops: &[PendingVectorOp]) -> (Vec<GpuTransform>, DefaultHasher) {
    let mut transforms = vec![GpuTransform::default()];
    let mut layout = DefaultHasher::new();
    for op in ops {
        let transform = op_gpu_transform(op);
        let slot = transforms
            .iter()
            .position(|value| *value == transform)
            .unwrap_or_else(|| {
                transforms.push(transform);
                transforms.len() - 1
            });
        // Equal arena slots can still be assigned to different operations.
        slot.hash(&mut layout);
    }
    (transforms, layout)
}

fn rebuild_vector_buffers(
    tolerance: f32,
    ops: &[PendingVectorOp],
    buffers: &mut CpuBuffers,
    reuse_geometry: bool,
    reuse_fill: bool,
    geometry_cache: &SharedVectorGeometryCache,
    stats: &mut ResourceChurnStats,
) {
    stats.vector_buffer_rebuilds += 1;
    if !reuse_geometry {
        stats.vector_geometry_rebuilds += 1;
        buffers.geometry.vertices.clear();
        buffers.geometry.indices.clear();
    }
    buffers.primitives.clear();
    if !reuse_fill {
        buffers.colors.clear();
        buffers.gradients.clear();
        buffers.mesh_paints.clear();
        buffers.materials.clear();
    }
    buffers.transforms.truncate(1);

    let mut next_color_id: u16 = 0;
    let mut next_gradient_id: u16 = 0;
    let mut next_material_id: u32 = 0;

    for op in ops {
        let transform_id = push_gpu_transform(buffers, op_gpu_transform(op));
        let prim_id = if reuse_fill {
            push_primitive_with_existing_fill(
                buffers,
                &op.fill,
                transform_id,
                &mut next_color_id,
                &mut next_gradient_id,
                &mut next_material_id,
                op.draw_range,
                op.light_mask,
            )
        } else {
            push_primitive_def(
                buffers,
                op.fill.clone(),
                op.material,
                transform_id,
                op.draw_range,
                op.light_mask,
            )
        };

        if reuse_geometry {
            continue;
        }

        let cache_key = VectorGeometryCacheKey {
            geometry_signature: op.geometry_signature,
            tolerance_bits: tolerance.to_bits(),
        };
        let mut cache_hit = false;
        {
            let mut cache = geometry_cache.borrow_mut();
            if let Some(geometry) = cache.get(&cache_key) {
                stats.vector_geometry_cache_hits += 1;
                stats.cached_vertices_reused += geometry.vertices.len() as u64;
                stats.cached_indices_reused += geometry.indices.len() as u64;
                append_cached_geometry(
                    buffers,
                    &geometry.vertices,
                    &geometry.indices,
                    prim_id,
                    op.geometry_signature,
                );
                cache_hit = true;
            }
        }
        if cache_hit {
            continue;
        }

        stats.vector_geometry_cache_misses += 1;
        let geometry = tessellate_vector_geometry(tolerance, op);
        stats.tessellated_vertices += geometry.vertices.len() as u64;
        stats.tessellated_indices += geometry.indices.len() as u64;
        append_cached_geometry(
            buffers,
            &geometry.vertices,
            &geometry.indices,
            prim_id,
            op.geometry_signature,
        );
        let insert_stats =
            geometry_cache
                .borrow_mut()
                .insert(cache_key, geometry.vertices, geometry.indices);
        stats.vector_geometry_cache_evictions += insert_stats.evicted_entries;
        stats.vector_geometry_cache_bytes = insert_stats.current_bytes as u64;
    }
}

#[derive(Default)]
struct StrokeProgressMap {
    endpoint_corrections: Vec<f32>,
}

impl StrokeProgressMap {
    fn correction_for_source(&self, source: VertexSource) -> f32 {
        let endpoint = match source {
            VertexSource::Endpoint { id } => id,
            VertexSource::Edge { from, .. } => from,
        };
        self.correction_for_endpoint(endpoint)
    }

    fn correction_for_endpoint(&self, endpoint: EndpointId) -> f32 {
        self.endpoint_corrections
            .get(endpoint.0 as usize)
            .copied()
            .unwrap_or(0.0)
    }
}

fn stroke_progress_map(path: &Path, tolerance: f32) -> StrokeProgressMap {
    let mut endpoint_corrections = Vec::new();
    let mut global_cursor = 0.0f32;
    let mut lyon_open_cursor = 0.0f32;
    let mut contour_correction = 0.0f32;
    let mut contour_length = 0.0f32;

    for event in path.iter() {
        match event {
            PathEvent::Begin { at: _ } => {
                contour_correction = global_cursor - lyon_open_cursor;
                contour_length = 0.0;
                endpoint_corrections.push(contour_correction);
            }
            PathEvent::Line { from, to } => {
                contour_length += line_length(from, to);
                endpoint_corrections.push(contour_correction);
            }
            PathEvent::Quadratic { from, ctrl, to } => {
                contour_length += QuadraticBezierSegment { from, ctrl, to }
                    .approximate_length(tolerance)
                    .max(0.0);
                endpoint_corrections.push(contour_correction);
            }
            PathEvent::Cubic {
                from,
                ctrl1,
                ctrl2,
                to,
            } => {
                contour_length += CubicBezierSegment {
                    from,
                    ctrl1,
                    ctrl2,
                    to,
                }
                .approximate_length(tolerance)
                .max(0.0);
                endpoint_corrections.push(contour_correction);
            }
            PathEvent::End { first, last, close } => {
                let closed = close;
                if closed {
                    contour_length += line_length(last, first);
                }
                global_cursor += contour_length;
                if !closed {
                    lyon_open_cursor += contour_length;
                }
            }
        }
    }

    StrokeProgressMap {
        endpoint_corrections,
    }
}

#[derive(Clone, Copy)]
struct SmoothingParams {
    angle_cut_degrees: f32,
    passes: usize,
}

fn smooth_lyon_path(path: &Path, smoothing: PathSmoothing) -> Path {
    let Some(params) = smoothing_params(smoothing) else {
        return path.clone();
    };

    let mut builder = Path::builder();
    let mut run = Vec::new();

    for event in path.iter() {
        match event {
            PathEvent::Begin { at } => {
                flush_smoothing_run(&mut builder, &mut run, params);
                builder.begin(at);
                run.clear();
                run.push(at);
            }
            PathEvent::Line { to, .. } => {
                if run.is_empty() {
                    builder.line_to(to);
                } else {
                    push_distinct_smoothing_point(&mut run, to);
                }
            }
            PathEvent::Quadratic { ctrl, to, .. } => {
                flush_smoothing_run(&mut builder, &mut run, params);
                builder.quadratic_bezier_to(ctrl, to);
                run.clear();
                run.push(to);
            }
            PathEvent::Cubic {
                ctrl1, ctrl2, to, ..
            } => {
                flush_smoothing_run(&mut builder, &mut run, params);
                builder.cubic_bezier_to(ctrl1, ctrl2, to);
                run.clear();
                run.push(to);
            }
            PathEvent::End { first, last, close } => {
                if close && smoothing_distance(last, first) > f32::EPSILON {
                    push_distinct_smoothing_point(&mut run, first);
                }
                flush_smoothing_run(&mut builder, &mut run, params);
                builder.end(close);
                run.clear();
            }
        }
    }

    flush_smoothing_run(&mut builder, &mut run, params);
    builder.build()
}

fn smoothing_params(smoothing: PathSmoothing) -> Option<SmoothingParams> {
    match smoothing {
        PathSmoothing::None => None,
        PathSmoothing::Light => Some(SmoothingParams {
            angle_cut_degrees: 130.0,
            passes: 1,
        }),
        PathSmoothing::Strong => Some(SmoothingParams {
            angle_cut_degrees: 95.0,
            passes: 2,
        }),
    }
}

fn flush_smoothing_run(
    builder: &mut lyon::path::path::Builder,
    run: &mut Vec<LyonPoint>,
    params: SmoothingParams,
) {
    let clean = clean_smoothing_points(run);
    if clean.len() < 2 {
        run.clear();
        return;
    }

    let mut cuts = vec![0usize];
    for index in 1..clean.len() - 1 {
        if smoothing_angle_degrees(clean[index - 1], clean[index], clean[index + 1])
            <= params.angle_cut_degrees
        {
            cuts.push(index);
        }
    }
    cuts.push(clean.len() - 1);

    for pair in cuts.windows(2) {
        let start = pair[0];
        let end = pair[1];
        if end <= start {
            continue;
        }
        let subrun = smooth_smoothing_points(&clean[start..=end], params.passes);
        emit_smoothing_subrun(builder, &subrun);
    }

    run.clear();
}

fn emit_smoothing_subrun(builder: &mut lyon::path::path::Builder, points: &[LyonPoint]) {
    if points.len() < 2 {
        return;
    }
    if points.len() == 2 {
        builder.line_to(points[1]);
        return;
    }

    for index in 0..points.len() - 1 {
        let p0 = if index == 0 {
            points[index]
        } else {
            points[index - 1]
        };
        let p1 = points[index];
        let p2 = points[index + 1];
        let p3 = if index + 2 < points.len() {
            points[index + 2]
        } else {
            points[index + 1]
        };

        let control_1 = p1 + (p2 - p0) * (1.0 / 6.0);
        let control_2 = p2 - (p3 - p1) * (1.0 / 6.0);
        builder.cubic_bezier_to(control_1, control_2, p2);
    }
}

fn smooth_smoothing_points(points: &[LyonPoint], passes: usize) -> Vec<LyonPoint> {
    if points.len() < 4 || passes == 0 {
        return points.to_vec();
    }

    let mut output = points.to_vec();
    for _ in 0..passes {
        let mut next = Vec::with_capacity(output.len());
        next.push(output[0]);
        for index in 1..output.len() - 1 {
            next.push(LyonPoint::new(
                output[index - 1].x * 0.25 + output[index].x * 0.5 + output[index + 1].x * 0.25,
                output[index - 1].y * 0.25 + output[index].y * 0.5 + output[index + 1].y * 0.25,
            ));
        }
        next.push(output[output.len() - 1]);
        output = next;
    }
    output
}

fn clean_smoothing_points(points: &[LyonPoint]) -> Vec<LyonPoint> {
    let mut clean = Vec::with_capacity(points.len());
    for point in points {
        push_distinct_smoothing_point(&mut clean, *point);
    }
    clean
}

fn push_distinct_smoothing_point(points: &mut Vec<LyonPoint>, point: LyonPoint) {
    if points
        .last()
        .map(|last| smoothing_distance(*last, point) > f32::EPSILON)
        .unwrap_or(true)
    {
        points.push(point);
    }
}

fn smoothing_angle_degrees(previous: LyonPoint, current: LyonPoint, next: LyonPoint) -> f32 {
    let vector_1 = previous - current;
    let vector_2 = next - current;
    let length_1 = vector_1.length();
    let length_2 = vector_2.length();
    if length_1 < f32::EPSILON || length_2 < f32::EPSILON {
        return 180.0;
    }
    let dot = ((vector_1.x * vector_2.x) + (vector_1.y * vector_2.y)) / (length_1 * length_2);
    dot.clamp(-1.0, 1.0).acos().to_degrees()
}

fn smoothing_distance(a: LyonPoint, b: LyonPoint) -> f32 {
    (a - b).length()
}

fn line_length(from: Point2D, to: Point2D) -> f32 {
    (to - from).length().max(0.0)
}

fn tessellate_vector_geometry(
    tolerance: f32,
    op: &PendingVectorOp,
) -> VertexBuffers<GpuVertex, u16> {
    let mut geometry = VertexBuffers::new();
    let smoothed_path;
    let path = if op.smoothing == PathSmoothing::None {
        &op.path
    } else {
        smoothed_path = smooth_lyon_path(&op.path, op.smoothing);
        &smoothed_path
    };
    match op.kind {
        PendingVectorOpKind::Fill => {
            // Match ordinary native/SVG fills and our mask coverage. Font outlines
            // can overlap within a glyph; even-odd winding punches holes there.
            let options = FillOptions::tolerance(tolerance).with_fill_rule(FillRule::NonZero);
            let mut geometry_builder =
                BuffersBuilder::new(&mut geometry, |vertex: FillVertex| GpuVertex {
                    position: vertex.position().to_array(),
                    normal: [0.0; 2],
                    prim_id: 0,
                    path_progress: 0.0,
                });
            if let Err(err) =
                FillTessellator::new().tessellate_path(path, &options, &mut geometry_builder)
            {
                log::warn!("{:?}", err);
            }
        }
        PendingVectorOpKind::Stroke(stroke_width, stroke_cap, stroke_join) => {
            let options = StrokeOptions::tolerance(tolerance)
                .with_line_width(stroke_width)
                .with_line_cap(match stroke_cap {
                    StrokeCap::Butt => lyon::tessellation::LineCap::Butt,
                    StrokeCap::Round => lyon::tessellation::LineCap::Round,
                    StrokeCap::Square => lyon::tessellation::LineCap::Square,
                })
                .with_line_join(match stroke_join {
                    StrokeJoin::Miter => lyon::tessellation::LineJoin::Miter,
                    StrokeJoin::Round => lyon::tessellation::LineJoin::Round,
                    StrokeJoin::Bevel => lyon::tessellation::LineJoin::Bevel,
                });
            let progress_map = stroke_progress_map(path, tolerance);
            let max_advancement = std::cell::Cell::new(0.0f32);
            {
                let mut geometry_builder =
                    BuffersBuilder::new(&mut geometry, |vertex: StrokeVertex| {
                        let advancement = vertex.advancement()
                            + progress_map.correction_for_source(vertex.source());
                        let path_progress = if advancement.is_finite() {
                            max_advancement.set(max_advancement.get().max(advancement));
                            advancement.max(0.0)
                        } else {
                            0.0
                        };
                        GpuVertex {
                            position: vertex.position().to_array(),
                            normal: vertex.normal().to_array(),
                            prim_id: 0,
                            path_progress,
                        }
                    });
                if let Err(err) =
                    StrokeTessellator::new().tessellate_path(path, &options, &mut geometry_builder)
                {
                    log::warn!("{:?}", err);
                }
            }
            let total_advancement = max_advancement.get();
            if total_advancement > f32::EPSILON {
                for vertex in &mut geometry.vertices {
                    vertex.path_progress =
                        (vertex.path_progress / total_advancement).clamp(0.0, 1.0);
                }
            }
        }
    }
    geometry
}

fn append_cached_geometry(
    buffers: &mut CpuBuffers,
    vertices: &[GpuVertex],
    indices: &[u16],
    prim_id: u32,
    geometry_signature: u64,
) {
    let vertex_offset = buffers.geometry.vertices.len();
    let Some(vertex_offset) = u16::try_from(vertex_offset).ok() else {
        log::warn!(
            "vector geometry cache append exceeded u16 vertex offset for signature {}",
            geometry_signature
        );
        return;
    };
    if indices
        .iter()
        .any(|index| (*index as usize) + vertex_offset as usize > u16::MAX as usize)
    {
        log::warn!(
            "vector geometry cache append exceeded u16 index capacity for signature {}",
            geometry_signature
        );
        return;
    }

    buffers
        .geometry
        .vertices
        .extend(vertices.iter().map(|vertex| {
            let mut vertex = *vertex;
            vertex.prim_id = prim_id;
            vertex
        }));
    buffers
        .geometry
        .indices
        .extend(indices.iter().map(|index| *index + vertex_offset));
}

fn cached_vector_geometry_bytes(vertex_capacity: usize, index_capacity: usize) -> usize {
    vertex_capacity
        .saturating_mul(std::mem::size_of::<GpuVertex>())
        .saturating_add(index_capacity.saturating_mul(std::mem::size_of::<u16>()))
        .saturating_add(std::mem::size_of::<(
            VectorGeometryCacheKey,
            CachedVectorGeometry,
        )>())
}

fn append_cpu_buffers(dst: &mut CpuBuffers, src: &CpuBuffers) {
    let vertex_offset = dst.geometry.vertices.len() as u16;
    let primitive_offset = dst.primitives.len() as u32;
    let src_uses_only_identity_transform =
        src.transforms.len() == 1 && src.transforms[0] == GpuTransform::default();
    let transform_offset = if src_uses_only_identity_transform {
        0
    } else {
        dst.transforms.len() as u32 - 1
    };
    let color_offset = dst.colors.len() as u16;
    let gradient_offset = dst.gradients.len() as u16;
    let material_offset = dst.materials.len() as u32;

    dst.geometry
        .vertices
        .extend(src.geometry.vertices.iter().map(|vertex| {
            let mut vertex = *vertex;
            vertex.prim_id += primitive_offset;
            vertex
        }));
    dst.geometry.indices.extend(
        src.geometry
            .indices
            .iter()
            .map(|index| index.saturating_add(vertex_offset)),
    );
    dst.primitives
        .extend(src.primitives.iter().map(|primitive| {
            let mut primitive = *primitive;
            if primitive.transform_id != 0 {
                primitive.transform_id += transform_offset;
            }
            if primitive.fill_type_flag == 0 {
                primitive.fill_id = primitive.fill_id.saturating_add(color_offset);
            } else {
                primitive.fill_id = primitive.fill_id.saturating_add(gradient_offset);
            }
            primitive.material_id = primitive.material_id.saturating_add(material_offset);
            primitive
        }));
    if !src_uses_only_identity_transform {
        dst.transforms
            .extend(src.transforms.iter().skip(1).copied());
    }
    dst.colors.extend(src.colors.iter().copied());
    dst.gradients.extend(src.gradients.iter().copied());
    dst.materials.extend(src.materials.iter().copied());
}

fn push_gpu_transform(buffers: &mut CpuBuffers, transform: GpuTransform) -> u32 {
    if let Some(index) = buffers
        .transforms
        .iter()
        .position(|existing| *existing == transform)
    {
        return index as u32;
    }
    let index = buffers.transforms.len() as u32;
    buffers.transforms.push(transform);
    index
}

fn kurbo_affine(transform: Transform2D) -> kurbo::Affine {
    kurbo::Affine::new(transform.to_array().map(|v| v as f64))
}

fn projected_box(bounds: Box2D, plane: pax_runtime_api::math::ProjectedPlane) -> Box2D {
    let rect = kurbo::Rect::new(
        bounds.min.x as f64,
        bounds.min.y as f64,
        bounds.max.x as f64,
        bounds.max.y as f64,
    );
    plane.coverage(rect, None).map_or_else(empty_box, |r| {
        Box2D::new(
            point(r.x0 as f32, r.y0 as f32),
            point(r.x1 as f32, r.y1 as f32),
        )
    })
}

fn would_exceed_batch_capacity(dst: &CpuBuffers, src: &CpuBuffers) -> bool {
    let extra_transforms = src.transforms.len().saturating_sub(1);

    dst.geometry.vertices.len() + src.geometry.vertices.len() > u16::MAX as usize
        || dst.primitives.len() + src.primitives.len() > MAX_BATCH_PRIMITIVES
        || dst.colors.len() + src.colors.len() > MAX_BATCH_COLORS
        || dst.gradients.len() + src.gradients.len() > MAX_BATCH_GRADIENTS
        || dst.materials.len() + src.materials.len() > MAX_BATCH_MATERIALS
        || dst.transforms.len() + extra_transforms > MAX_BATCH_TRANSFORMS
}

fn hash_vector_fills(ops: &[PendingVectorOp]) -> u64 {
    let mut hasher = DefaultHasher::new();
    ops.len().hash(&mut hasher);
    for op in ops {
        hash_fill_bits(&op.fill, &mut hasher);
        hash_material_bits(&op.material, &mut hasher);
    }
    hasher.finish()
}

fn hash_vector_primitives(ops: &[PendingVectorOp]) -> u64 {
    let mut hasher = DefaultHasher::new();
    ops.len().hash(&mut hasher);
    for op in ops {
        op.light_mask.hash(&mut hasher);
        for value in op.draw_range.as_gpu_range() {
            value.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn hash_vector_transforms(ops: &[PendingVectorOp]) -> u64 {
    let mut hasher = DefaultHasher::new();
    ops.len().hash(&mut hasher);
    for op in ops {
        bytemuck::bytes_of(&op_gpu_transform(op)).hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(feature = "3d")]
type SpatialCoverage = Vec<[f64; 2]>;
#[cfg(not(feature = "3d"))]
type SpatialCoverage = ();

fn compute_vector_node_extent(ops: &[PendingVectorOp]) -> (Box2D, SpatialCoverage) {
    let mut bounds: Option<Box2D> = None;
    #[cfg(feature = "3d")]
    let mut coverage = Vec::with_capacity(ops.len() * 4);
    for op in ops {
        let Some(path_bounds) = op.path_bounds else {
            continue;
        };
        // Smoothed cubic controls extend by at most one sixth of the input span.
        let mut local = if op.smoothing == PathSmoothing::None {
            path_bounds
        } else {
            path_bounds.inflate(path_bounds.width() / 6., path_bounds.height() / 6.)
        };
        if let PendingVectorOpKind::Stroke(width, cap, join) = op.kind {
            // Lyon expands the stroke in local space, before scale, shear or projection.
            let reach = if join == StrokeJoin::Miter {
                StrokeOptions::DEFAULT_MITER_LIMIT
            } else if cap == StrokeCap::Square {
                std::f32::consts::SQRT_2
            } else {
                1.
            };
            local = expand_box(local, width.abs() * 0.5 * reach);
        }
        let op_bounds = if let Some(plane) = op.projection {
            projected_box(local, plane)
        } else {
            transform_box(local, &op.transform)
        };
        #[cfg(feature = "3d")]
        if let Some(plane) = op.projection {
            coverage.extend(
                plane
                    .footprint(
                        kurbo::Rect::new(
                            local.min.x as f64,
                            local.min.y as f64,
                            local.max.x as f64,
                            local.max.y as f64,
                        ),
                        None,
                    )
                    .into_iter()
                    .map(|p| [p.x, p.y]),
            );
        } else {
            #[cfg(feature = "3d")]
            if matches!(op.kind, PendingVectorOpKind::Stroke(..)) {
                coverage.extend(spatial::box_polygon(expand_box(op_bounds, 1.0)));
            } else {
                // Preserve the projected parallelogram instead of its screen-aligned box.
                // A near-edge-on plane extrapolates to enormous false depths in that box.
                for p in spatial::box_polygon(local) {
                    let p = op
                        .transform
                        .transform_point(point(p[0] as f32, p[1] as f32));
                    coverage.push([p.x as f64, p.y as f64]);
                }
            }
        }
        bounds = Some(match bounds {
            Some(existing) => union_boxes(existing, op_bounds),
            None => op_bounds,
        });
    }
    #[cfg(feature = "3d")]
    let coverage = spatial::convex_hull(coverage);
    #[cfg(not(feature = "3d"))]
    let coverage = ();
    (bounds.unwrap_or_else(empty_box), coverage)
}

fn path_control_bounds(path: &Path) -> Option<Box2D> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    let mut visit = |point: Point2D| {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    };

    for event in path.iter() {
        match event {
            PathEvent::Begin { at } => visit(at),
            PathEvent::Line { from, to } => {
                visit(from);
                visit(to);
            }
            PathEvent::Quadratic { from, ctrl, to } => {
                visit(from);
                visit(ctrl);
                visit(to);
            }
            PathEvent::Cubic {
                from,
                ctrl1,
                ctrl2,
                to,
            } => {
                visit(from);
                visit(ctrl1);
                visit(ctrl2);
                visit(to);
            }
            PathEvent::End { first, last, .. } => {
                visit(first);
                visit(last);
            }
        }
    }

    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(Box2D {
            min: point(min_x, min_y),
            max: point(max_x, max_y),
        })
    } else {
        None
    }
}

fn transform_box(bounds: Box2D, transform: &Transform2D) -> Box2D {
    let corners = [
        bounds.min,
        point(bounds.max.x, bounds.min.y),
        point(bounds.min.x, bounds.max.y),
        bounds.max,
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for corner in corners {
        let transformed = transform.transform_point(corner);
        min_x = min_x.min(transformed.x);
        min_y = min_y.min(transformed.y);
        max_x = max_x.max(transformed.x);
        max_y = max_y.max(transformed.y);
    }
    Box2D {
        min: point(min_x, min_y),
        max: point(max_x, max_y),
    }
}

#[cfg(feature = "3d")]
fn raster_margin(viewport: Box2D, [dx, dy]: [f32; 2]) -> f32 {
    // Include a device pixel for rasterization and f32 rounding at the chart origin.
    let chart_extent = [
        viewport.min.x,
        viewport.min.y,
        viewport.max.x,
        viewport.max.y,
    ]
    .into_iter()
    .map(f32::abs)
    .fold(0., f32::max);
    dx.min(dy).recip() + 8. * f32::EPSILON * chart_extent
}

fn expand_box(bounds: Box2D, inset: f32) -> Box2D {
    Box2D {
        min: point(bounds.min.x - inset, bounds.min.y - inset),
        max: point(bounds.max.x + inset, bounds.max.y + inset),
    }
}

fn union_boxes(left: Box2D, right: Box2D) -> Box2D {
    Box2D {
        min: point(left.min.x.min(right.min.x), left.min.y.min(right.min.y)),
        max: point(left.max.x.max(right.max.x), left.max.y.max(right.max.y)),
    }
}

fn empty_box() -> Box2D {
    Box2D {
        min: point(0.0, 0.0),
        max: point(0.0, 0.0),
    }
}

fn boxes_intersect(left: &Box2D, right: &Box2D) -> bool {
    left.min.x <= right.max.x
        && left.max.x >= right.min.x
        && left.min.y <= right.max.y
        && left.max.y >= right.min.y
}

fn axis_aligned_rect_scissor(
    path: &Path,
    transform: &Transform2D,
    dpr: [f32; 2],
) -> Option<ScissorRect> {
    const EPSILON: f32 = 0.001;
    let mut points = Vec::new();
    for event in path.iter() {
        match event {
            PathEvent::Begin { at } => {
                push_unique_point(&mut points, transform.transform_point(at))
            }
            PathEvent::Line { to, .. } => {
                push_unique_point(&mut points, transform.transform_point(to));
            }
            PathEvent::End { close, .. } => {
                if !close {
                    return None;
                }
            }
            PathEvent::Quadratic { .. } | PathEvent::Cubic { .. } => return None,
        }
    }

    if points.len() > 1 && points_close(points[0], *points.last().unwrap(), EPSILON) {
        points.pop();
    }
    if points.len() != 4 {
        return None;
    }

    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for point in &points {
        push_unique_scalar(&mut xs, point.x, EPSILON);
        push_unique_scalar(&mut ys, point.y, EPSILON);
    }
    if xs.len() != 2 || ys.len() != 2 {
        return None;
    }
    xs.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    ys.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let rect = ScissorRect {
        min_x: xs[0],
        min_y: ys[0],
        max_x: xs[1],
        max_y: ys[1],
    };
    if rect.max_x - rect.min_x <= EPSILON || rect.max_y - rect.min_y <= EPSILON {
        return None;
    }
    // Scissors cover whole physical pixels. Rounding a fractional edge outward
    // leaks oversized ImageFit::Fill artwork beyond an adjacent gradient. Use
    // stencil coverage there so clips and painted edges share the same samples.
    if ![
        rect.min_x * dpr[0],
        rect.max_x * dpr[0],
        rect.min_y * dpr[1],
        rect.max_y * dpr[1],
    ]
    .iter()
    .all(|edge| edge.is_finite() && edge.fract() == 0.0)
    {
        return None;
    }
    let has_all_corners = [
        (rect.min_x, rect.min_y),
        (rect.max_x, rect.min_y),
        (rect.max_x, rect.max_y),
        (rect.min_x, rect.max_y),
    ]
    .iter()
    .all(|(x, y)| {
        points
            .iter()
            .any(|point| (point.x - *x).abs() <= EPSILON && (point.y - *y).abs() <= EPSILON)
    });
    has_all_corners.then_some(rect)
}

fn push_unique_point(points: &mut Vec<Point2D>, point: Point2D) {
    const EPSILON: f32 = 0.001;
    if points
        .last()
        .is_some_and(|previous| points_close(*previous, point, EPSILON))
    {
        return;
    }
    points.push(point);
}

fn points_close(left: Point2D, right: Point2D, epsilon: f32) -> bool {
    (left.x - right.x).abs() <= epsilon && (left.y - right.y).abs() <= epsilon
}

fn push_unique_scalar(values: &mut Vec<f32>, value: f32, epsilon: f32) {
    if !values
        .iter()
        .any(|existing| (*existing - value).abs() <= epsilon)
    {
        values.push(value);
    }
}

fn hash_fill_bits<H: Hasher>(fill: &Fill, state: &mut H) {
    match fill {
        Fill::Mesh {
            rows,
            pos,
            main_axis,
            off_axis,
        } => {
            3u8.hash(state);
            rows.len().hash(state);
            for row in rows {
                row.len().hash(state);
                for (position, color) in row {
                    position[0].to_bits().hash(state);
                    position[1].to_bits().hash(state);
                    hash_color_bits(color, state);
                }
            }
            for value in [
                pos.x,
                pos.y,
                main_axis.x,
                main_axis.y,
                off_axis.x,
                off_axis.y,
            ] {
                value.to_bits().hash(state);
            }
        }
        Fill::Blend(terms) => {
            2u8.hash(state);
            terms.len().hash(state);
            for (fill, weight) in terms {
                hash_fill_bits(fill, state);
                weight.to_bits().hash(state);
            }
        }
        Fill::Solid(color) => {
            0u8.hash(state);
            hash_color_bits(color, state);
        }
        Fill::Gradient {
            gradient_type,
            pos,
            main_axis,
            off_axis,
            stops,
        } => {
            1u8.hash(state);
            match gradient_type {
                GradientType::Linear => 0u8.hash(state),
                GradientType::Radial { focal_point } => {
                    1u8.hash(state);
                    focal_point.x.to_bits().hash(state);
                    focal_point.y.to_bits().hash(state);
                }
            }
            pos.x.to_bits().hash(state);
            pos.y.to_bits().hash(state);
            main_axis.x.to_bits().hash(state);
            main_axis.y.to_bits().hash(state);
            off_axis.x.to_bits().hash(state);
            off_axis.y.to_bits().hash(state);
            stops.len().hash(state);
            for stop in stops {
                hash_color_bits(&stop.color, state);
                stop.stop.to_bits().hash(state);
            }
        }
    }
}

fn hash_material_bits<H: Hasher>(material: &Material, state: &mut H) {
    material.unlit.hash(state);
    material.frosted.to_bits().hash(state);
    for value in material.coefficients {
        value.to_bits().hash(state);
    }
    for value in material.emissive {
        value.to_bits().hash(state);
    }
}

fn hash_color_bits<H: Hasher>(color: &Color, state: &mut H) {
    for value in color.rgba {
        value.to_bits().hash(state);
    }
}

fn to_gpu_material(material: Material) -> GpuMaterial {
    if material.unlit {
        return GpuMaterial {
            surface: [0.; 4],
            coefficients: [-1.0, 0.0, 0.0, 0.0],
            emissive: [0.0; 4],
        };
    }

    GpuMaterial {
        surface: [material.frosted, 0., 0., 0.],
        coefficients: material.coefficients,
        emissive: material.emissive,
    }
}

fn to_gpu_scene_lighting(lighting: &SceneLighting) -> GpuSceneLighting {
    let m = lighting.surface_to_world;
    let mut out = GpuSceneLighting {
        surface_to_world_x: [m[0], m[2], m[4], 0.],
        surface_to_world_y: [m[1], m[3], m[5], 0.],
        view: lighting.view,
        ambient: [
            lighting.ambient_color.rgba[0],
            lighting.ambient_color.rgba[1],
            lighting.ambient_color.rgba[2],
            lighting.ambient_intensity.max(0.0),
        ],
        meta: [
            lighting.active as u32,
            0,
            lighting.ambient_is_authored as u32,
            0,
        ],
        ..GpuSceneLighting::default()
    };

    let count = lighting.lights.len().min(MAX_SCENE_LIGHTS);
    out.meta[1] = count as u32;
    for (index, light) in lighting.lights.iter().take(count).enumerate() {
        // Strip extent and directional orientation share a uniform slot;
        // the shader discriminates them by shape. No per-strip buffer or draw.
        let direction = if light.shape == LightShape::Strip {
            light.half_extent
        } else {
            light.direction
        };
        out.lights[index] = GpuSceneLight {
            position: [light.position[0], light.position[1], light.position[2], 0.0],
            direction: [direction[0], direction[1], direction[2], 0.0],
            color: [
                light.color.rgba[0],
                light.color.rgba[1],
                light.color.rgba[2],
                light.intensity.max(0.0),
            ],
            params: [
                match light.shape {
                    LightShape::Point => 0.0,
                    LightShape::Directional => 1.0,
                    LightShape::Strip => 2.0,
                },
                light.radius.max(0.0),
                0.0,
                0.0,
            ],
        };
    }

    out
}

// Every mixture is sampled in one fragment invocation; drawing its leaves over
// each other would apply source-over repeatedly and change transparent colors.
fn append_gradient_paints(
    out: &mut Vec<GpuGradient>,
    meshes: &mut Vec<crate::render_backend::mesh_paint::MeshInput>,
    fill: Fill,
    weight: f32,
) {
    match fill {
        Fill::Mesh {
            rows,
            pos,
            main_axis,
            off_axis,
        } => {
            let index = meshes.len();
            let input = crate::render_backend::mesh_paint::MeshInput::new(
                rows,
                [main_axis.to_array(), off_axis.to_array()],
            );
            let mut gradient = GpuGradient {
                type_id: 3,
                weight,
                position: pos.to_array(),
                main_axis: main_axis.to_array(),
                off_axis: off_axis.to_array(),
                _padding_0: index as u32,
                ..Default::default()
            };
            gradient.colors[0] = input.domain;
            meshes.push(input);
            out.push(gradient);
        }
        Fill::Blend(terms) => {
            for (fill, inner_weight) in terms {
                append_gradient_paints(out, meshes, fill, weight * inner_weight);
            }
        }
        Fill::Solid(color) => {
            let mut paint = GpuGradient {
                type_id: 2,
                weight,
                ..Default::default()
            };
            paint.colors[0] = color.rgba;
            out.push(paint);
        }
        Fill::Gradient {
            gradient_type,
            pos,
            main_axis,
            off_axis,
            stops,
        } => {
            if stops.len() > 8 {
                log::warn!("can't draw gradients with more than 8 stops. truncating.");
            }
            let mut paint = GpuGradient {
                type_id: match gradient_type {
                    GradientType::Linear => 0,
                    GradientType::Radial { .. } => 1,
                },
                focal_point: match gradient_type {
                    GradientType::Radial { focal_point } => focal_point.to_array(),
                    GradientType::Linear => [0.0; 2],
                },
                position: pos.to_array(),
                main_axis: main_axis.to_array(),
                off_axis: off_axis.to_array(),
                stop_count: stops.len().min(8) as u32,
                weight,
                ..Default::default()
            };
            for (i, stop) in stops.iter().take(8).enumerate() {
                paint.colors[i] = stop.color.rgba;
                paint.stops[i] = stop.stop;
            }
            out.push(paint);
        }
    }
}

fn push_primitive_def(
    buffers: &mut CpuBuffers,
    fill: Fill,
    material: Material,
    transform_id: u32,
    draw_range: DrawRange,
    light_mask: u32,
) -> u32 {
    let (fill_id, fill_type_flag, paint_count) = match fill {
        Fill::Solid(color) => {
            let fill_id = buffers.colors.len() as u16;
            buffers.colors.push(GpuColor { color: color.rgba });
            (fill_id, 0, 1)
        }
        fill => {
            let fill_id =
                u16::try_from(buffers.gradients.len()).expect("paint buffer index overflow");
            let is_blend = matches!(fill, Fill::Blend(_));
            append_gradient_paints(&mut buffers.gradients, &mut buffers.mesh_paints, fill, 1.0);
            let count = buffers.gradients.len() - usize::from(fill_id);
            (fill_id, if is_blend { 2 } else { 1 }, count as u32)
        }
    };
    let material_id = buffers.materials.len() as u32;
    buffers.materials.push(to_gpu_material(material));
    let primitive = GpuPrimitive {
        fill_id,
        fill_type_flag,
        material_id,
        transform_id,
        z_index: 0,
        draw_range: draw_range.as_gpu_range(),
        light_mask,
        paint_count,
        _padding: [0; 2],
    };
    let prim_id = buffers.primitives.len() as u32;
    buffers.primitives.push(primitive);
    prim_id
}

fn push_primitive_with_existing_fill(
    buffers: &mut CpuBuffers,
    fill: &Fill,
    transform_id: u32,
    next_color_id: &mut u16,
    next_gradient_id: &mut u16,
    next_material_id: &mut u32,
    draw_range: DrawRange,
    light_mask: u32,
) -> u32 {
    let (fill_id, fill_type_flag, paint_count) = match fill {
        Fill::Solid(_) => {
            let fill_id = *next_color_id;
            *next_color_id = next_color_id.saturating_add(1);
            (fill_id, 0, 1)
        }
        Fill::Blend(_) => {
            let fill_id = *next_gradient_id;
            let count = fill.paint_count();
            *next_gradient_id = next_gradient_id
                .checked_add(u16::try_from(count).expect("paint count overflow"))
                .expect("paint buffer index overflow");
            (fill_id, 2, count as u32)
        }
        Fill::Gradient { .. } | Fill::Mesh { .. } => {
            let fill_id = *next_gradient_id;
            *next_gradient_id = next_gradient_id.saturating_add(1);
            (fill_id, 1, 1)
        }
    };
    let material_id = *next_material_id;
    *next_material_id = next_material_id.saturating_add(1);
    let prim_id = buffers.primitives.len() as u32;
    buffers.primitives.push(GpuPrimitive {
        fill_id,
        fill_type_flag,
        material_id,
        transform_id,
        z_index: 0,
        draw_range: draw_range.as_gpu_range(),
        light_mask,
        paint_count,
        _padding: [0; 2],
    });
    prim_id
}

fn hash_vector_path(path: &Path, kind: PendingVectorOpKind, smoothing: PathSmoothing) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    smoothing.hash(&mut hasher);
    match kind {
        PendingVectorOpKind::Fill => 0u8.hash(&mut hasher),
        PendingVectorOpKind::Stroke(width, cap, join) => {
            1u8.hash(&mut hasher);
            width.to_bits().hash(&mut hasher);
            cap.hash(&mut hasher);
            join.hash(&mut hasher);
        }
    }
    for event in path.iter() {
        match event {
            PathEvent::Begin { at } => {
                0u8.hash(&mut hasher);
                at.x.to_bits().hash(&mut hasher);
                at.y.to_bits().hash(&mut hasher);
            }
            PathEvent::Line { from, to } => {
                1u8.hash(&mut hasher);
                from.x.to_bits().hash(&mut hasher);
                from.y.to_bits().hash(&mut hasher);
                to.x.to_bits().hash(&mut hasher);
                to.y.to_bits().hash(&mut hasher);
            }
            PathEvent::Quadratic { from, ctrl, to } => {
                2u8.hash(&mut hasher);
                from.x.to_bits().hash(&mut hasher);
                from.y.to_bits().hash(&mut hasher);
                ctrl.x.to_bits().hash(&mut hasher);
                ctrl.y.to_bits().hash(&mut hasher);
                to.x.to_bits().hash(&mut hasher);
                to.y.to_bits().hash(&mut hasher);
            }
            PathEvent::Cubic {
                from,
                ctrl1,
                ctrl2,
                to,
            } => {
                3u8.hash(&mut hasher);
                from.x.to_bits().hash(&mut hasher);
                from.y.to_bits().hash(&mut hasher);
                ctrl1.x.to_bits().hash(&mut hasher);
                ctrl1.y.to_bits().hash(&mut hasher);
                ctrl2.x.to_bits().hash(&mut hasher);
                ctrl2.y.to_bits().hash(&mut hasher);
                to.x.to_bits().hash(&mut hasher);
                to.y.to_bits().hash(&mut hasher);
            }
            PathEvent::End { last, first, close } => {
                4u8.hash(&mut hasher);
                last.x.to_bits().hash(&mut hasher);
                last.y.to_bits().hash(&mut hasher);
                first.x.to_bits().hash(&mut hasher);
                first.y.to_bits().hash(&mut hasher);
                close.hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

fn hash_clip_geometry(geometry: &VertexBuffers<stencil::Vertex, u32>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    geometry.indices.hash(&mut hasher);
    for vertex in &geometry.vertices {
        vertex.position[0].to_bits().hash(&mut hasher);
        vertex.position[1].to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

fn tessellate_clip_geometry(path: &Path, tolerance: f32) -> VertexBuffers<stencil::Vertex, u32> {
    tessellate_clip_with(&mut FillTessellator::new(), path, tolerance)
}

fn tessellate_clip_with(
    tessellator: &mut FillTessellator,
    path: &Path,
    tolerance: f32,
) -> VertexBuffers<stencil::Vertex, u32> {
    // A Mask combines every coverage contour from its source subtree into one
    // compound clip path. Non-zero winding preserves their documented union;
    // even-odd fill would cancel regions covered by an even number of shapes.
    let options = FillOptions::tolerance(tolerance).with_fill_rule(FillRule::NonZero);
    let mut geometry = VertexBuffers::new();
    let mut geometry_builder =
        BuffersBuilder::new(&mut geometry, |vertex: FillVertex| stencil::Vertex {
            position: vertex.position().to_array(),
        });
    if let Err(err) = tessellator.tessellate_path(path, &options, &mut geometry_builder) {
        log::warn!("{:?}", err);
    }
    geometry
}

fn clip_stack_sync<'a>(
    current_clip_stack: &[u32],
    desired_clip_stack: &[ClipReference],
    clip_arena: &'a ClipArena,
) -> (usize, Vec<stencil::SceneClipDraw<'a>>) {
    let desired_stencil_clip_ids: Vec<u32> = desired_clip_stack
        .iter()
        .filter_map(|clip| match clip {
            ClipReference::Stencil { clip_id } => Some(*clip_id),
            ClipReference::Scissor(_) | ClipReference::Alpha { .. } => None,
        })
        .collect();
    let shared_prefix = current_clip_stack
        .iter()
        .zip(desired_stencil_clip_ids.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let mut clip_draws = Vec::new();
    for clip_id in desired_stencil_clip_ids.iter().skip(shared_prefix) {
        let Some(entry) = clip_arena.get(*clip_id) else {
            log::error!("missing clip arena entry for clip {}", clip_id);
            continue;
        };
        clip_draws.push(stencil::SceneClipDraw {
            draw: stencil::ClipDraw {
                clip_id: *clip_id,
                geometry_signature: entry.geometry_signature,
                geometry: &entry.geometry,
            },
            raster_bounds: entry.raster_bounds,
        });
    }
    (shared_prefix, clip_draws)
}

fn update_current_clip_stack(
    current_clip_stack: &mut Vec<u32>,
    shared_prefix: usize,
    clip_draws: &[stencil::SceneClipDraw<'_>],
) {
    current_clip_stack.truncate(shared_prefix);
    current_clip_stack.extend(clip_draws.iter().map(|clip| clip.draw.clip_id));
}

fn push_primitive_segment<'a>(
    segments: &mut Vec<PrimitiveBatchSegment<'a>>,
    current_clip_stack: &mut Vec<u32>,
    desired_clip_stack: &[ClipReference],
    clip_arena: &'a ClipArena,
    index_start: usize,
    index_end: usize,
) {
    if index_end <= index_start {
        return;
    }
    let (shared_prefix, clip_draws) =
        clip_stack_sync(current_clip_stack, desired_clip_stack, clip_arena);
    update_current_clip_stack(current_clip_stack, shared_prefix, &clip_draws);
    segments.push(PrimitiveBatchSegment {
        alpha_mask: alpha_for_clip_stack(desired_clip_stack),
        stencil_depth: shared_prefix as u32,
        clips: clip_draws,
        scissor: scissor_for_clip_stack(desired_clip_stack),
        index_start: index_start as u32,
        index_count: (index_end - index_start) as u32,
    });
}

fn push_primitive_batch<'a>(
    batches: &mut Vec<PrimitiveBatch<'a>>,
    buffers: CpuBuffers,
    segments: Vec<PrimitiveBatchSegment<'a>>,
) {
    if segments.is_empty() {
        return;
    }
    batches.push(PrimitiveBatch { buffers, segments });
}

fn push_retained_segment<'a>(
    segments: &mut Vec<RetainedBatchSegment<'a>>,
    current_clip_stack: &mut Vec<u32>,
    desired_clip_stack: &[ClipReference],
    clip_arena: &'a ClipArena,
    draws: Vec<RetainedDraw<'a>>,
) {
    let (shared_prefix, clip_draws) =
        clip_stack_sync(current_clip_stack, desired_clip_stack, clip_arena);
    update_current_clip_stack(current_clip_stack, shared_prefix, &clip_draws);
    // Carry each stencil transition beside its draws. Encoding all transitions
    // first would make siblings observe the final stencil instead of their own.
    segments.push(RetainedBatchSegment {
        run: RetainedBatchRun {
            alpha_mask: alpha_for_clip_stack(desired_clip_stack),
            stencil_index: current_clip_stack.len() as u32,
            scissor: scissor_for_clip_stack(desired_clip_stack),
            draws,
        },
        stencil_depth: shared_prefix as u32,
        clips: clip_draws,
    });
}

fn scissor_for_clip_stack(clip_stack: &[ClipReference]) -> Option<ScissorRect> {
    let mut scissor = None;
    for clip in clip_stack {
        let ClipReference::Scissor(rect) = clip else {
            continue;
        };
        scissor = Some(match scissor {
            Some(existing) => intersect_scissor_rects(existing, *rect),
            None => *rect,
        });
    }
    scissor
}

fn alpha_for_clip_stack(stack: &[ClipReference]) -> Option<u32> {
    stack.iter().rev().find_map(|clip| match clip {
        ClipReference::Alpha { owner } => Some(*owner),
        _ => None,
    })
}

fn intersect_scissor_rects(left: ScissorRect, right: ScissorRect) -> ScissorRect {
    ScissorRect {
        min_x: left.min_x.max(right.min_x),
        min_y: left.min_y.max(right.min_y),
        max_x: left.max_x.min(right.max_x),
        max_y: left.max_y.min(right.max_y),
    }
}

fn collect_active_clip_signatures(
    scene: &HashMap<u32, RetainedNode>,
    clip_arena: &ClipArena,
) -> HashSet<u64> {
    let mut signatures = HashSet::new();
    for node in scene.values() {
        for clip in node.clip_stack() {
            let ClipReference::Stencil { clip_id } = clip else {
                continue;
            };
            if let Some(entry) = clip_arena.get(*clip_id) {
                signatures.insert(entry.geometry_signature);
            }
        }
    }
    signatures
}

fn clip_stacks_match(left: &[ClipReference], right: &[ClipReference]) -> bool {
    left == right
}

#[derive(Debug, Clone, Copy)]
/// One color stop in a GPU gradient fill.
pub struct GradientStop {
    pub color: Color,
    pub stop: f32,
}

#[derive(Debug, Clone, Copy)]
/// Shape of a GPU gradient fill.
pub enum GradientType {
    Linear,
    /// Unit outer circle centered at `pos`, mapped by `main_axis`/`off_axis`.
    /// Stops are normalized (0..1); the focal point is in that unit circle's space.
    Radial {
        focal_point: Point2D,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// Linear RGBA color used by the low-level renderer.
pub struct Color {
    pub(crate) rgba: [f32; 4],
}

impl Color {
    /// Construct a color from linear RGBA channels in the range 0.0-1.0.
    pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { rgba: [r, g, b, a] }
    }

    /// Construct a color from HSV plus alpha, with hue normalized to 0.0-1.0.
    pub fn hsva(h: f32, s: f32, v: f32, a: f32) -> Self {
        let i = (h * 6.0).floor() as i32;
        let f = h * 6.0 - i as f32;
        let p = v * (1.0 - s);
        let q = v * (1.0 - f * s);
        let t = v * (1.0 - (1.0 - f) * s);

        let (r, g, b) = match i % 6 {
            0 => (v, t, p),
            1 => (q, v, p),
            2 => (p, v, t),
            3 => (p, q, v),
            4 => (t, p, v),
            _ => (v, p, q),
        };
        Self { rgba: [r, g, b, a] }
    }

    /// Construct a color from HLC/Lab-style components plus alpha.
    // Credit piet library: https://docs.rs/piet/latest/src/piet/color.rs.html#130-173
    pub fn hlca(h: f32, l: f32, c: f32, a: f32) -> Self {
        // The reverse transformation from Lab to XYZ, see
        // https://en.wikipedia.org/wiki/CIELAB_color_space
        fn f_inv(t: f32) -> f32 {
            let d = 6. / 29.;
            if t > d {
                t.powi(3)
            } else {
                3. * d * d * (t - 4. / 29.)
            }
        }
        let th = h * (std::f32::consts::PI / 180.);
        let a_2 = c * th.cos();
        let b = c * th.sin();
        let ll = (l + 16.) * (1. / 116.);
        // Produce raw XYZ values
        let x = f_inv(ll + a_2 * (1. / 500.));
        let y = f_inv(ll);
        let z = f_inv(ll - b * (1. / 200.));
        // This matrix is the concatenation of three sources.
        // First, the white point is taken to be ICC standard D50, so
        // the diagonal matrix of [0.9642, 1, 0.8249]. Note that there
        // is some controversy around this value. However, it matches
        // the other matrices, thus minimizing chroma error.
        //
        // Second, an adaption matrix from D50 to D65. This is the
        // inverse of the recommended D50 to D65 adaptation matrix
        // from the W3C sRGB spec:
        // https://www.w3.org/Graphics/Color/srgb
        //
        // Finally, the conversion from XYZ to linear sRGB values,
        // also taken from the W3C sRGB spec.
        let r_lin = 3.02172918 * x - 1.61692294 * y - 0.40480625 * z;
        let g_lin = -0.94339358 * x + 1.91584267 * y + 0.02755094 * z;
        let b_lin = 0.06945666 * x - 0.22903204 * y + 1.15957526 * z;
        fn gamma(u: f32) -> f32 {
            if u <= 0.0031308 {
                12.92 * u
            } else {
                1.055 * u.powf(1. / 2.4) - 0.055
            }
        }
        Self {
            rgba: [
                gamma(r_lin).clamp(0.0, 1.0),
                gamma(g_lin).clamp(0.0, 1.0),
                gamma(b_lin).clamp(0.0, 1.0),
                a,
            ],
        }
    }
}

#[derive(Debug, Clone)]
/// Fill style for a tessellated vector path.
pub enum Fill {
    /// Row-connected mesh in normalized paint coordinates. The axes map that domain to scene
    /// coordinates; row order fixes connectivity independently of each anchor's x/y position.
    Mesh {
        rows: Vec<Vec<([f32; 2], Color)>>,
        pos: Point2D,
        main_axis: Vector2D,
        off_axis: Vector2D,
    },
    /// Weighted premultiplied paint mixture, sampled before compositing.
    Blend(Vec<(Fill, f32)>),
    Solid(Color),
    Gradient {
        gradient_type: GradientType,
        pos: Point2D,
        main_axis: Vector2D,
        off_axis: Vector2D,
        stops: Vec<GradientStop>,
    },
}

impl Fill {
    fn paint_count(&self) -> usize {
        match self {
            Self::Blend(terms) => terms.iter().map(|(f, _)| f.paint_count()).sum(),
            _ => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// Light-reactive material coefficients for a tessellated vector path.
/// Defaults to unlit; use an explicit material to opt into scene lighting.
pub struct Material {
    /// Strength of the grain-modulated broad sheen, clamped to 0–1.
    pub frosted: f32,
    pub coefficients: [f32; 4],
    pub emissive: [f32; 4],
    pub unlit: bool,
}

impl Material {
    /// Adds a frosted sheen without changing the underlying paint alpha.
    pub fn with_frosted(mut self, strength: f32) -> Self {
        self.frosted = strength.clamp(0., 1.);
        self
    }

    pub fn matte() -> Self {
        Self {
            frosted: 0.,
            coefficients: [1.0, 0.82, 0.08, 0.78],
            emissive: [0.0; 4],
            unlit: false,
        }
    }

    pub fn custom(
        ambient: f32,
        diffuse: f32,
        specular: f32,
        roughness: f32,
        emissive: Color,
        emissive_intensity: f32,
    ) -> Self {
        Self {
            coefficients: [
                ambient.clamp(0.0, 8.0),
                diffuse.clamp(0.0, 8.0),
                specular.clamp(0.0, 8.0),
                roughness.clamp(0.0, 1.0),
            ],
            emissive: [
                emissive.rgba[0],
                emissive.rgba[1],
                emissive.rgba[2],
                emissive_intensity.max(0.0),
            ],
            unlit: false,
            frosted: 0.,
        }
    }

    pub fn unlit() -> Self {
        Self {
            coefficients: [0.0; 4],
            emissive: [0.0; 4],
            unlit: true,
            frosted: 0.,
        }
    }
}

impl Default for Material {
    fn default() -> Self {
        Self::unlit()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Shape of a scene light.
pub enum LightShape {
    Point,
    Directional,
    Strip,
}

#[derive(Debug, Clone, Copy, PartialEq)]
/// A resolved scene light for the low-level renderer.
pub struct SceneLight {
    pub shape: LightShape,
    pub position: [f32; 3],
    /// Vector from a strip's center to one endpoint; ignored for other shapes.
    pub half_extent: [f32; 3],
    pub direction: [f32; 3],
    pub color: Color,
    pub intensity: f32,
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq)]
/// Resolved lighting state for one retained vector scene.
pub struct SceneLighting {
    /// Logical canvas-content to unscrolled world coordinates, in affine coefficient order.
    /// The renderer compensates its physical tile's base transform internally.
    pub surface_to_world: [f32; 6],
    /// World eye position (w=1), or direction toward the viewer (w=0).
    pub view: [f32; 4],
    pub active: bool,
    pub ambient_is_authored: bool,
    pub ambient_color: Color,
    pub ambient_intensity: f32,
    pub lights: Vec<SceneLight>,
}

impl Default for SceneLighting {
    fn default() -> Self {
        Self {
            surface_to_world: [1., 0., 0., 1., 0., 0.],
            view: [0., 0., 1., 0.],
            active: false,
            ambient_is_authored: false,
            ambient_color: Color::rgba(1.0, 1.0, 1.0, 1.0),
            ambient_intensity: 1.0,
            lights: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// Stroke end-cap style.
pub enum StrokeCap {
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
/// Stroke join style.
pub enum StrokeJoin {
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone)]
/// Stroke style for a tessellated vector path.
pub struct Stroke {
    pub fill: Fill,
    pub weight: f32,
    pub cap: StrokeCap,
    pub join: StrokeJoin,
}

#[derive(Debug, Clone, Copy)]
/// Normalized visible range for a stroked vector path.
pub struct DrawRange {
    pub start: f32,
    pub end: f32,
    pub enabled: bool,
}

impl DrawRange {
    pub fn disabled() -> Self {
        Self {
            start: 0.0,
            end: 1.0,
            enabled: false,
        }
    }

    pub fn enabled(start: f32, end: f32) -> Self {
        Self {
            start,
            end,
            enabled: true,
        }
    }

    fn as_gpu_range(&self) -> [f32; 4] {
        [
            self.start.clamp(0.0, 1.0),
            self.end.clamp(0.0, 1.0),
            if self.enabled { 1.0 } else { 0.0 },
            0.0,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_transform_identity_survives_more_than_480_live_transforms() {
        let mut arena = TransformArena::new();
        let identity = GpuTransform::default();
        let mut slots = HashSet::new();
        for node_id in 0..600 {
            let transform = GpuTransform {
                transform: Transform2D::translation(node_id as f32 + 1.0, 7.0).to_arrays(),
                opacity: 0.5,
                ..identity
            };
            let (_, ids) = arena.sync_node(node_id, &[identity, transform]);
            slots.insert(ids[1]);
        }
        assert_eq!(arena.slots[0].transform, identity.transform);
        assert_eq!(arena.slots[0].opacity, 1.0);
        assert!(!slots.contains(&0));
        assert_eq!(slots.len(), 600);
    }

    #[test]
    fn retained_transform_slots_are_stable_and_reused_without_aliases() {
        let mut arena = TransformArena::new();
        let identity = GpuTransform::default();
        let mut owned = Vec::new();
        for frame in 0..8 {
            let mut live = HashSet::new();
            for node in 0..1000 {
                let transform = GpuTransform {
                    transform: Transform2D::translation(node as f32, frame as f32).to_arrays(),
                    opacity: (node % 10) as f32 / 10.0,
                    ..identity
                };
                let (keys, ids) = arena.sync_node(node, &[identity, transform]);
                assert!(live.insert(ids[1]));
                assert_ne!(ids[1], 0);
                assert_eq!(arena.slots[ids[1] as usize].transform, transform.transform);
                assert_eq!(arena.slots[ids[1] as usize].opacity, transform.opacity);
                if frame == 0 {
                    owned.push((keys, ids[1]));
                } else {
                    assert_eq!(ids[1], owned[node as usize].1);
                }
            }
            assert_eq!(arena.slots.len(), 1001);
        }
        for (keys, _) in owned.iter().step_by(2) {
            arena.release_keys(keys);
        }
        let retained: HashSet<_> = owned
            .iter()
            .skip(1)
            .step_by(2)
            .map(|entry| entry.1)
            .collect();
        let mut reused = HashSet::new();
        for node in 1000..1500 {
            let (_, ids) = arena.sync_node(node, &[identity, identity]);
            assert!(reused.insert(ids[1]));
            assert!(!retained.contains(&ids[1]));
        }
        assert_eq!(arena.slots.len(), 1001);
        assert_eq!(arena.entries.len(), 1000);
        assert_eq!(arena.slots[0].transform, identity.transform);
    }

    #[test]
    fn empty_stencil_proof_follows_the_current_geometry_in_a_reused_slot() {
        let mut arena = ClipArena::new();
        let clips = [
            ClipReference::Alpha { owner: 5 },
            ClipReference::Stencil { clip_id: 0 },
            ClipReference::Scissor(ScissorRect {
                min_x: 0.,
                min_y: 0.,
                max_x: 1.,
                max_y: 1.,
            }),
        ];
        assert!(
            !arena.has_empty_stencil(&clips),
            "a missing slot is inconclusive"
        );
        let transform = Transform2D::identity();
        let (key, _, _) = arena
            .sync_clip(5, 0, 1, VertexBuffers::new(), transform)
            .unwrap();
        assert!(arena.has_empty_stencil(&clips));
        let triangle = VertexBuffers {
            vertices: [[0., 0.], [1., 0.], [0., 1.]]
                .map(|position| stencil::Vertex { position })
                .to_vec(),
            indices: vec![0, 1, 2],
        };
        let (_, _, changed) = arena.sync_clip(5, 0, 2, triangle, transform).unwrap();
        assert!(changed);
        assert!(!arena.has_empty_stencil(&clips));
        arena.release_keys(&[key]);
        assert!(!arena.has_empty_stencil(&clips));
    }

    #[test]
    fn stencil_damage_tracks_occupied_shape_and_transform_changes() {
        let mut arena = ClipArena::new();
        let mut update = |width, transform| {
            let geometry = tessellate_clip_geometry(&rect_path(width, 8.), 0.1);
            let signature = hash_clip_geometry(&geometry);
            let (_, _, changed) = arena
                .sync_clip(5, 0, signature, geometry, transform)
                .unwrap();
            changed
        };
        let origin = Transform2D::identity();
        let translated = Transform2D::translation(1., 0.);
        assert!(!update(8., origin));
        assert!(!update(8., origin));
        assert!(update(9., origin));
        assert!(update(9., translated));
        assert!(!update(9., translated));
    }

    #[test]
    fn clip_slots_grow_and_reuse_only_released_owners() {
        let mut arena = ClipArena::new();
        let mut keys = Vec::new();
        for node in 0..1000 {
            let (key, id, _) = arena
                .sync_clip(
                    node,
                    0,
                    node as u64,
                    VertexBuffers::new(),
                    Transform2D::translation(node as f32, 0.0),
                )
                .unwrap();
            assert_eq!(id, node);
            keys.push(key);
        }
        arena.release_keys(&keys[..500]);
        for node in 1000..1500 {
            let (_, id, _) = arena
                .sync_clip(
                    node,
                    0,
                    node as u64,
                    VertexBuffers::new(),
                    Transform2D::translation(node as f32, 0.0),
                )
                .unwrap();
            assert!(id < 500);
            assert_eq!(arena.get(id).unwrap().geometry_signature, node as u64);
        }
        for node in 500..1000 {
            assert_eq!(arena.get(node).unwrap().geometry_signature, node as u64);
        }
        assert_eq!(arena.slots.len(), 1000);
        assert_eq!(arena.entries.len(), 1000);
    }

    fn rect_path(width: f32, height: f32) -> Path {
        let mut builder = Path::builder();
        builder.begin(point(0.0, 0.0));
        builder.line_to(point(width, 0.0));
        builder.line_to(point(width, height));
        builder.line_to(point(0.0, height));
        builder.end(true);
        builder.build()
    }

    fn two_closed_rects_path(width: f32, height: f32, gap: f32) -> Path {
        let mut builder = Path::builder();
        builder.begin(point(0.0, 0.0));
        builder.line_to(point(width, 0.0));
        builder.line_to(point(width, height));
        builder.line_to(point(0.0, height));
        builder.end(true);

        let x = width + gap;
        builder.begin(point(x, 0.0));
        builder.line_to(point(x + width, 0.0));
        builder.line_to(point(x + width, height));
        builder.line_to(point(x, height));
        builder.end(true);
        builder.build()
    }

    fn two_overlapping_rects_path(width: f32, height: f32, overlap: f32) -> Path {
        two_closed_rects_path(width, height, -overlap)
    }

    fn tessellated_area(geometry: &VertexBuffers<stencil::Vertex, u32>) -> f32 {
        geometry
            .indices
            .chunks_exact(3)
            .map(|triangle| {
                let a = geometry.vertices[triangle[0] as usize].position;
                let b = geometry.vertices[triangle[1] as usize].position;
                let c = geometry.vertices[triangle[2] as usize].position;
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() * 0.5
            })
            .sum()
    }

    #[test]
    fn compound_clip_keeps_triangles_past_the_sixteen_bit_vertex_limit() {
        let mut path = Path::builder();
        for i in 0..22_000 {
            let x = (i % 200) as f32 * 2.;
            let y = (i / 200) as f32 * 2.;
            path.begin(point(x, y));
            path.line_to(point(x + 1., y));
            path.line_to(point(x, y + 1.));
            path.end(true);
        }
        let geometry = tessellate_clip_geometry(&path.build(), 0.1);
        assert!(geometry.indices.iter().any(|&i| i > u32::from(u16::MAX)));
        assert_eq!(tessellated_area(&geometry), 11_000.);
    }

    #[test]
    fn axis_aligned_rect_clip_becomes_scissor() {
        let transform = Transform2D::from_array([2.0, 0.0, 0.0, 3.0, 5.0, 7.0]);
        let scissor =
            axis_aligned_rect_scissor(&rect_path(10.0, 5.0), &transform, [1.0, 1.0]).unwrap();
        assert_eq!(scissor.min_x, 5.0);
        assert_eq!(scissor.min_y, 7.0);
        assert_eq!(scissor.max_x, 25.0);
        assert_eq!(scissor.max_y, 22.0);
    }

    #[test]
    fn sheared_rect_clip_stays_on_stencil_path() {
        let transform = Transform2D::from_array([1.0, 0.5, 0.0, 1.0, 0.0, 0.0]);
        assert!(axis_aligned_rect_scissor(&rect_path(10.0, 5.0), &transform, [1.0, 1.0]).is_none());
    }

    #[test]
    fn fractional_rect_clip_uses_physical_pixel_alignment() {
        let path = rect_path(10.0, 6.0);
        let transform = Transform2D::translation(0.5, 0.5);
        assert!(axis_aligned_rect_scissor(&path, &transform, [1.0, 1.0]).is_none());
        assert!(axis_aligned_rect_scissor(&path, &transform, [2.0, 2.0]).is_some());
        assert!(axis_aligned_rect_scissor(&path, &transform, [2.0, 3.0]).is_none());
        let transform = Transform2D::translation(1.0, 1.0);
        assert!(axis_aligned_rect_scissor(&path, &transform, [1.25, 1.25]).is_none());
    }

    fn test_clip_arena() -> ClipArena {
        let mut arena = ClipArena::new();
        for node_id in 0..3 {
            let geometry = tessellate_clip_geometry(&rect_path(10.0, 10.0), 0.1);
            arena
                .sync_clip(
                    node_id,
                    0,
                    hash_clip_geometry(&geometry),
                    geometry,
                    Transform2D::translation(node_id as f32 * 10.0, 0.0),
                )
                .unwrap();
        }
        arena
    }

    #[test]
    fn retained_siblings_draw_before_their_stencil_is_replaced_or_popped() {
        let arena = test_clip_arena();
        let mut current = Vec::new();
        let mut segments = Vec::new();
        let root = ClipReference::Stencil { clip_id: 0 };
        for clips in [
            vec![root, ClipReference::Stencil { clip_id: 1 }],
            vec![root, ClipReference::Stencil { clip_id: 2 }],
            vec![root],
            vec![],
        ] {
            push_retained_segment(&mut segments, &mut current, &clips, &arena, Vec::new());
        }
        let mut stencil = Vec::new();
        let mut draws = Vec::new();
        for segment in segments {
            stencil.truncate(segment.stencil_depth as usize);
            stencil.extend(segment.clips.iter().map(|clip| clip.draw.clip_id));
            assert_eq!(segment.run.stencil_index, stencil.len() as u32);
            draws.push(stencil.clone());
        }
        assert_eq!(
            draws,
            vec![vec![0, 1], vec![0, 2], vec![0], vec![]]
        );
    }

    #[test]
    fn retained_scissor_and_alpha_changes_preserve_stencil_batching() {
        let arena = test_clip_arena();
        let mut current = Vec::new();
        let mut segments = Vec::new();
        let root = ClipReference::Stencil { clip_id: 0 };
        push_retained_segment(&mut segments, &mut current, &[root], &arena, Vec::new());
        for clip in [
            ClipReference::Scissor(ScissorRect {
                min_x: 1.0,
                min_y: 2.0,
                max_x: 3.0,
                max_y: 4.0,
            }),
            ClipReference::Alpha { owner: 5 },
        ] {
            push_retained_segment(
                &mut segments,
                &mut current,
                &[root, clip],
                &arena,
                Vec::new(),
            );
        }
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].clips.len(), 1);
        assert!(segments[1..].iter().all(|segment| segment.clips.is_empty()
            && segment.stencil_depth == 1
            && segment.run.stencil_index == 1));
        assert!(segments[1].run.scissor.is_some());
        assert_eq!(segments[2].run.alpha_mask, Some(5));
        assert_eq!(current, vec![0]);
    }

    #[test]
    fn overlapping_clip_contours_form_a_union() {
        let geometry = tessellate_clip_geometry(
            &two_overlapping_rects_path(10.0, 10.0, 5.0),
            DEFAULT_TESSELLATION_TOLERANCE,
        );
        assert!((tessellated_area(&geometry) - 150.0).abs() < 0.01);
    }

    #[test]
    fn ordinary_fills_preserve_overlaps_and_opposite_winding_holes() {
        let mut hole = Path::builder();
        hole.begin(point(0.0, 0.0));
        hole.line_to(point(10.0, 0.0));
        hole.line_to(point(10.0, 10.0));
        hole.line_to(point(0.0, 10.0));
        hole.end(true);
        // The inner contour runs in the opposite direction.
        hole.begin(point(3.0, 3.0));
        hole.line_to(point(3.0, 7.0));
        hole.line_to(point(7.0, 7.0));
        hole.line_to(point(7.0, 3.0));
        hole.end(true);

        for (path, area) in [
            (two_overlapping_rects_path(10.0, 10.0, 5.0), 150.0),
            (hole.build(), 84.0),
        ] {
            let op = PendingVectorOp {
                path_bounds: path_control_bounds(&path),
                #[cfg(feature = "3d")]
                lighting_surface: None,
                geometry_signature: hash_vector_path(
                    &path,
                    PendingVectorOpKind::Fill,
                    PathSmoothing::None,
                ),
                path,
                fill: Fill::Solid(Color::rgba(1.0, 1.0, 1.0, 1.0)),
                material: Material::default(),
                light_mask: 0,
                transform: Transform2D::identity(),
                projection: None,
                opacity: 1.0,
                kind: PendingVectorOpKind::Fill,
                draw_range: DrawRange::disabled(),
                smoothing: PathSmoothing::None,
            };
            let geometry = tessellate_vector_geometry(DEFAULT_TESSELLATION_TOLERANCE, &op);
            let coverage = VertexBuffers {
                vertices: geometry
                    .vertices
                    .iter()
                    .map(|v| stencil::Vertex {
                        position: v.position,
                    })
                    .collect(),
                indices: geometry.indices.into_iter().map(u32::from).collect(),
            };
            assert!((tessellated_area(&coverage) - area).abs() < 0.01);
        }
    }

    #[test]
    fn vector_cache_memory_snapshot_tracks_current_geometry_and_shared_identity() {
        let geometry = Rc::new(RefCell::new(VectorGeometryCache::default()));
        let resources = Rc::new(RefCell::new(VectorResourceCache::default()));
        let empty = snapshot_vector_caches(&geometry, &resources);
        assert_eq!(empty.geometry_entries, 0);
        assert_eq!(empty.resource_entries, 0);
        assert_eq!(empty.resource_cache_only_bytes, 0);
        assert_eq!(empty.resource_externally_held_bytes, 0);
        let key = VectorGeometryCacheKey {
            geometry_signature: 7,
            tolerance_bits: DEFAULT_TESSELLATION_TOLERANCE.to_bits(),
        };
        let mut vertices = Vec::with_capacity(512);
        vertices.push(GpuVertex::default());
        let bytes = cached_vector_geometry_bytes(vertices.capacity(), 0);
        geometry.borrow_mut().insert(key, vertices, Vec::new());
        let clock = geometry.borrow().clock;

        let occupied = snapshot_vector_caches(&geometry, &resources);
        let sibling_geometry = Rc::clone(&geometry);
        let sibling_resources = Rc::clone(&resources);
        assert_eq!(
            occupied,
            snapshot_vector_caches(&sibling_geometry, &sibling_resources)
        );
        assert_eq!(occupied.geometry_entries, 1);
        assert_eq!(occupied.geometry_bytes, bytes);
        assert_eq!(occupied.geometry_max_bytes, MAX_VECTOR_GEOMETRY_CACHE_BYTES);
        assert_eq!(occupied.resource_max_bytes, MAX_VECTOR_RESOURCE_CACHE_BYTES);
        assert_eq!(geometry.borrow().clock, clock);

        geometry.borrow_mut().insert(key, Vec::new(), Vec::new());
        let smaller = snapshot_vector_caches(&geometry, &resources);
        assert_eq!(smaller.geometry_bytes, cached_vector_geometry_bytes(0, 0));
        assert!(smaller.geometry_bytes < occupied.geometry_bytes);
        assert_eq!(smaller.geometry_cache_id, empty.geometry_cache_id);
        assert_eq!(smaller.resource_cache_id, empty.resource_cache_id);
    }

    #[test]
    fn vector_cache_memory_snapshot_borrows_resource_owners_and_observes_release() {
        let cache_only = Rc::new(());
        let shared = Rc::new(());
        let external = Rc::clone(&shared);
        let weak = Rc::downgrade(&cache_only);
        let entries = [(&cache_only, 17), (&shared, 29)];
        assert_eq!(
            resource_cache_ownership(entries.into_iter()),
            ResourceCacheOwnership {
                cache_only_entries: 1,
                cache_only_bytes: 17,
                externally_held_entries: 1,
                externally_held_bytes: 29,
            }
        );
        assert_eq!(Rc::strong_count(&cache_only), 1);
        assert_eq!(Rc::strong_count(&shared), 2);
        assert_eq!(weak.strong_count(), 1);
        drop(external);
        assert_eq!(
            resource_cache_ownership(entries.into_iter()),
            ResourceCacheOwnership {
                cache_only_entries: 2,
                cache_only_bytes: 46,
                externally_held_entries: 0,
                externally_held_bytes: 0,
            }
        );
        assert_eq!(
            resource_cache_ownership(std::iter::empty::<(&Rc<()>, usize)>()),
            ResourceCacheOwnership::default()
        );
    }

    #[test]
    fn vector_geometry_cache_charges_reserved_capacity_and_evicts_least_recently_used() {
        let geometry = |capacity| {
            let mut vertices = Vec::with_capacity(capacity);
            vertices.push(GpuVertex::default());
            let mut indices = Vec::with_capacity(capacity);
            indices.push(0);
            (vertices, indices)
        };
        let key = |geometry_signature| VectorGeometryCacheKey {
            geometry_signature,
            tolerance_bits: DEFAULT_TESSELLATION_TOLERANCE.to_bits(),
        };
        let (first_vertices, first_indices) = geometry(1);
        let (second_vertices, second_indices) = geometry(1);
        let (large_vertices, large_indices) = geometry(512);
        assert_eq!(first_vertices.len(), large_vertices.len());
        assert_eq!(first_indices.len(), large_indices.len());
        let small_bytes =
            cached_vector_geometry_bytes(first_vertices.capacity(), first_indices.capacity());
        let large_bytes =
            cached_vector_geometry_bytes(large_vertices.capacity(), large_indices.capacity());
        assert!(large_bytes > small_bytes);
        let mut cache = VectorGeometryCache {
            max_bytes: small_bytes + large_bytes,
            ..Default::default()
        };
        cache.insert(key(1), first_vertices, first_indices);
        cache.insert(key(2), second_vertices, second_indices);
        assert!(cache.get(&key(1)).is_some());

        let stats = cache.insert(key(3), large_vertices, large_indices);

        assert_eq!(stats.evicted_entries, 1);
        assert_eq!(stats.current_bytes, small_bytes + large_bytes);
        assert!(cache.get(&key(1)).is_some());
        assert!(cache.get(&key(2)).is_none());
        let retained = cache.get(&key(3)).unwrap();
        assert_eq!(retained.vertices.len(), 1);
        assert_eq!(retained.indices, [0]);
    }

    #[test]
    fn vector_geometry_cache_rejects_oversized_capacity_and_accounts_replacement() {
        let key = VectorGeometryCacheKey {
            geometry_signature: 1,
            tolerance_bits: DEFAULT_TESSELLATION_TOLERANCE.to_bits(),
        };
        let vertices = vec![GpuVertex::default()];
        let indices = vec![0];
        let small_bytes = cached_vector_geometry_bytes(vertices.capacity(), indices.capacity());
        let mut cache = VectorGeometryCache {
            max_bytes: small_bytes,
            ..Default::default()
        };
        cache.insert(key, vertices, indices);
        let mut oversized = Vec::with_capacity(512);
        oversized.push(GpuVertex::default());

        let rejected = cache.insert(key, oversized, vec![0]);

        assert_eq!(rejected.evicted_entries, 0);
        assert_eq!(rejected.current_bytes, small_bytes);
        assert_eq!(cache.get(&key).unwrap().vertices.capacity(), 1);
        let replaced = cache.insert(key, Vec::new(), Vec::new());
        assert_eq!(replaced.evicted_entries, 0);
        assert_eq!(replaced.current_bytes, cached_vector_geometry_bytes(0, 0));
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn vector_geometry_cache_bounds_empty_entries_and_saturates_byte_accounting() {
        let entry_bytes = cached_vector_geometry_bytes(0, 0);
        assert!(entry_bytes > 0);
        assert_eq!(cached_vector_geometry_bytes(usize::MAX, 0), usize::MAX);
        assert_eq!(cached_vector_geometry_bytes(0, usize::MAX), usize::MAX);
        let mut cache = VectorGeometryCache {
            max_bytes: entry_bytes * 2,
            ..Default::default()
        };
        for geometry_signature in 0..10 {
            cache.insert(
                VectorGeometryCacheKey {
                    geometry_signature,
                    tolerance_bits: DEFAULT_TESSELLATION_TOLERANCE.to_bits(),
                },
                Vec::new(),
                Vec::new(),
            );
        }
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.current_bytes, entry_bytes * 2);
    }

    #[test]
    fn vector_geometry_cache_reuses_tessellation_and_remaps_primitive_ids() {
        let path = rect_path(10.0, 5.0);
        let op = PendingVectorOp {
            path_bounds: path_control_bounds(&path),
            #[cfg(feature = "3d")]
            lighting_surface: None,
            path: path.clone(),
            fill: Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
            material: Material::default(),
            light_mask: 0,
            transform: Transform2D::identity(),
            projection: None,
            opacity: 1.0,
            kind: PendingVectorOpKind::Fill,
            geometry_signature: hash_vector_path(
                &path,
                PendingVectorOpKind::Fill,
                PathSmoothing::None,
            ),
            draw_range: DrawRange::disabled(),
            smoothing: PathSmoothing::None,
        };
        let ops = vec![
            PendingVectorOp {
                path_bounds: path_control_bounds(&path),
                #[cfg(feature = "3d")]
                lighting_surface: None,
                path,
                fill: Fill::Solid(Color::rgba(0.0, 1.0, 0.0, 1.0)),
                material: Material::default(),
                light_mask: 0,
                transform: Transform2D::identity(),
                projection: None,
                opacity: 1.0,
                kind: PendingVectorOpKind::Fill,
                geometry_signature: op.geometry_signature,
                draw_range: DrawRange::disabled(),
                smoothing: PathSmoothing::None,
            },
            op,
        ];
        let cache = Rc::new(RefCell::new(VectorGeometryCache::default()));
        let mut stats = ResourceChurnStats::default();
        let mut buffers = new_cpu_buffers();

        rebuild_vector_buffers(
            DEFAULT_TESSELLATION_TOLERANCE,
            &ops,
            &mut buffers,
            false,
            false,
            &cache,
            &mut stats,
        );

        assert_eq!(stats.vector_geometry_cache_misses, 1);
        assert_eq!(stats.vector_geometry_cache_hits, 1);
        assert!(buffers
            .geometry
            .vertices
            .iter()
            .any(|vertex| vertex.prim_id == 0));
        assert!(buffers
            .geometry
            .vertices
            .iter()
            .any(|vertex| vertex.prim_id == 1));

        let mut second_stats = ResourceChurnStats::default();
        let mut second_buffers = new_cpu_buffers();
        rebuild_vector_buffers(
            DEFAULT_TESSELLATION_TOLERANCE,
            &ops,
            &mut second_buffers,
            false,
            false,
            &cache,
            &mut second_stats,
        );

        assert_eq!(second_stats.vector_geometry_cache_misses, 0);
        assert_eq!(second_stats.vector_geometry_cache_hits, 2);
        assert_eq!(second_stats.tessellated_vertices, 0);
        assert_eq!(
            buffers.geometry.vertices.len(),
            second_buffers.geometry.vertices.len()
        );
        for (left, right) in buffers
            .geometry
            .vertices
            .iter()
            .zip(second_buffers.geometry.vertices.iter())
        {
            assert_eq!(left.position, right.position);
            assert_eq!(left.prim_id, right.prim_id);
        }
        assert_eq!(buffers.geometry.indices, second_buffers.geometry.indices);
    }

    #[test]
    fn draw_range_changes_do_not_rebuild_stroke_geometry() {
        let path = rect_path(10.0, 5.0);
        let kind = PendingVectorOpKind::Stroke(2.0, StrokeCap::Butt, StrokeJoin::Miter);
        let geometry_signature = hash_vector_path(&path, kind, PathSmoothing::None);
        let ops = vec![
            PendingVectorOp {
                path_bounds: path_control_bounds(&path),
                #[cfg(feature = "3d")]
                lighting_surface: None,
                path: path.clone(),
                fill: Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
                material: Material::default(),
                light_mask: 0,
                transform: Transform2D::identity(),
                projection: None,
                opacity: 1.0,
                kind,
                geometry_signature,
                draw_range: DrawRange::enabled(0.0, 0.5),
                smoothing: PathSmoothing::None,
            },
            PendingVectorOp {
                path_bounds: path_control_bounds(&path),
                #[cfg(feature = "3d")]
                lighting_surface: None,
                path,
                fill: Fill::Solid(Color::rgba(0.0, 1.0, 0.0, 1.0)),
                material: Material::default(),
                light_mask: 0,
                transform: Transform2D::identity(),
                projection: None,
                opacity: 1.0,
                kind,
                geometry_signature,
                draw_range: DrawRange::enabled(0.25, 0.75),
                smoothing: PathSmoothing::None,
            },
        ];
        let cache = Rc::new(RefCell::new(VectorGeometryCache::default()));
        let mut stats = ResourceChurnStats::default();
        let mut buffers = new_cpu_buffers();

        rebuild_vector_buffers(
            DEFAULT_TESSELLATION_TOLERANCE,
            &ops,
            &mut buffers,
            false,
            false,
            &cache,
            &mut stats,
        );

        assert_eq!(stats.vector_geometry_cache_misses, 1);
        assert_eq!(stats.vector_geometry_cache_hits, 1);
        assert_eq!(buffers.primitives[0].draw_range, [0.0, 0.5, 1.0, 0.0]);
        assert_eq!(buffers.primitives[1].draw_range, [0.25, 0.75, 1.0, 0.0]);
        assert!(buffers
            .geometry
            .vertices
            .iter()
            .any(|vertex| vertex.path_progress > 0.0 && vertex.path_progress < 1.0));
    }

    #[test]
    fn paint_bounds_contain_transformed_strokes_and_smoothed_paths() {
        let mut path = Path::builder();
        path.begin(point(-3., 11.));
        path.line_to(point(12., -8.));
        path.line_to(point(5., 14.));
        path.line_to(point(19., 8.));
        path.end(false);
        let path = path.build();
        for (kind, smoothing) in [
            (
                PendingVectorOpKind::Stroke(8., StrokeCap::Butt, StrokeJoin::Miter),
                PathSmoothing::None,
            ),
            (
                PendingVectorOpKind::Stroke(8., StrokeCap::Square, StrokeJoin::Bevel),
                PathSmoothing::None,
            ),
            (PendingVectorOpKind::Fill, PathSmoothing::Strong),
        ] {
            let op = PendingVectorOp {
                path_bounds: path_control_bounds(&path),
                #[cfg(feature = "3d")]
                lighting_surface: None,
                geometry_signature: hash_vector_path(&path, kind, smoothing),
                path: path.clone(),
                fill: Fill::Solid(Color::rgba(1., 1., 1., 1.)),
                material: Material::default(),
                light_mask: 0,
                transform: Transform2D::new(-2., 0.375, 0.625, 3., 75.5, -20.25),
                projection: None,
                opacity: 1.,
                kind,
                draw_range: DrawRange::disabled(),
                smoothing,
            };
            let (bounds, _) = compute_vector_node_extent(std::slice::from_ref(&op));
            let mesh = tessellate_vector_geometry(DEFAULT_TESSELLATION_TOLERANCE, &op);
            assert!(!mesh.vertices.is_empty());
            for vertex in mesh.vertices {
                let [x, y] = vertex.position;
                let point = op.transform.transform_point(point(x, y));
                assert!(
                    bounds.contains_inclusive(point),
                    "{point:?} outside {bounds:?}"
                );
            }
        }
    }

    #[test]
    fn closed_subpaths_keep_compound_path_progress() {
        let path = two_closed_rects_path(10.0, 5.0, 20.0);
        let kind = PendingVectorOpKind::Stroke(1.0, StrokeCap::Butt, StrokeJoin::Miter);
        let op = PendingVectorOp {
            path_bounds: path_control_bounds(&path),
            #[cfg(feature = "3d")]
            lighting_surface: None,
            path: path.clone(),
            fill: Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
            material: Material::default(),
            light_mask: 0,
            transform: Transform2D::identity(),
            projection: None,
            opacity: 1.0,
            kind,
            geometry_signature: hash_vector_path(&path, kind, PathSmoothing::None),
            draw_range: DrawRange::enabled(0.0, 1.0),
            smoothing: PathSmoothing::None,
        };

        let geometry = tessellate_vector_geometry(DEFAULT_TESSELLATION_TOLERANCE, &op);
        let first_rect_progress = geometry
            .vertices
            .iter()
            .filter(|vertex| vertex.position[0] < 20.0)
            .map(|vertex| vertex.path_progress)
            .collect::<Vec<_>>();
        let second_rect_progress = geometry
            .vertices
            .iter()
            .filter(|vertex| vertex.position[0] > 20.0)
            .map(|vertex| vertex.path_progress)
            .collect::<Vec<_>>();

        let first_max = first_rect_progress
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let second_min = second_rect_progress
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min);
        let second_max = second_rect_progress
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);

        assert!(!first_rect_progress.is_empty());
        assert!(!second_rect_progress.is_empty());
        assert!(first_max <= 0.6, "first closed contour reached {first_max}");
        assert!(
            second_min >= 0.4,
            "second closed contour restarted at {second_min}"
        );
        assert!(second_max > 0.9, "compound path did not reach the end");
    }

    #[test]
    fn draw_range_changes_refresh_primitives_without_rebuilding_geometry() {
        let path = rect_path(10.0, 5.0);
        let kind = PendingVectorOpKind::Stroke(2.0, StrokeCap::Butt, StrokeJoin::Miter);
        let geometry_signature = hash_vector_path(&path, kind, PathSmoothing::None);
        let make_ops = |draw_range| {
            vec![PendingVectorOp {
                path_bounds: path_control_bounds(&path),
                #[cfg(feature = "3d")]
                lighting_surface: None,
                path: path.clone(),
                fill: Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
                material: Material::default(),
                light_mask: 0,
                transform: Transform2D::identity(),
                projection: None,
                opacity: 1.0,
                kind,
                geometry_signature,
                draw_range,
                smoothing: PathSmoothing::None,
            }]
        };
        let cache = Rc::new(RefCell::new(VectorGeometryCache::default()));
        let mut stats = ResourceChurnStats::default();
        let mut buffers = new_cpu_buffers();

        rebuild_vector_buffers(
            DEFAULT_TESSELLATION_TOLERANCE,
            &make_ops(DrawRange::enabled(0.0, 0.5)),
            &mut buffers,
            false,
            false,
            &cache,
            &mut stats,
        );
        let vertices = buffers.geometry.vertices.clone();
        let indices = buffers.geometry.indices.clone();

        let mut update_stats = ResourceChurnStats::default();
        rebuild_vector_buffers(
            DEFAULT_TESSELLATION_TOLERANCE,
            &make_ops(DrawRange::enabled(0.25, 0.75)),
            &mut buffers,
            true,
            true,
            &cache,
            &mut update_stats,
        );

        assert_eq!(update_stats.vector_geometry_rebuilds, 0);
        assert_eq!(buffers.geometry.vertices.len(), vertices.len());
        for (left, right) in buffers.geometry.vertices.iter().zip(vertices.iter()) {
            assert_eq!(left.position, right.position);
            assert_eq!(left.normal, right.normal);
            assert_eq!(left.prim_id, right.prim_id);
            assert_eq!(left.path_progress, right.path_progress);
        }
        assert_eq!(buffers.geometry.indices, indices);
        assert_eq!(buffers.primitives[0].draw_range, [0.25, 0.75, 1.0, 0.0]);
    }

    #[test]
    fn draw_range_changes_are_part_of_primitive_signature() {
        let path = rect_path(10.0, 5.0);
        let kind = PendingVectorOpKind::Stroke(2.0, StrokeCap::Butt, StrokeJoin::Miter);
        let geometry_signature = hash_vector_path(&path, kind, PathSmoothing::None);
        let make_ops = |draw_range| {
            vec![PendingVectorOp {
                path_bounds: path_control_bounds(&path),
                #[cfg(feature = "3d")]
                lighting_surface: None,
                path: path.clone(),
                fill: Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
                material: Material::default(),
                light_mask: 0,
                transform: Transform2D::identity(),
                projection: None,
                opacity: 1.0,
                kind,
                geometry_signature,
                draw_range,
                smoothing: PathSmoothing::None,
            }]
        };

        assert_ne!(
            hash_vector_primitives(&make_ops(DrawRange::enabled(0.0, 0.5))),
            hash_vector_primitives(&make_ops(DrawRange::enabled(0.25, 0.75)))
        );
    }

    #[test]
    fn smoothing_changes_geometry_signature_not_primitive_signature() {
        let path = rect_path(10.0, 5.0);
        let kind = PendingVectorOpKind::Stroke(2.0, StrokeCap::Butt, StrokeJoin::Round);
        let unsmoothed = hash_vector_path(&path, kind, PathSmoothing::None);
        let smoothed = hash_vector_path(&path, kind, PathSmoothing::Strong);
        let make_op = |smoothing, geometry_signature| PendingVectorOp {
            path_bounds: path_control_bounds(&path),
            #[cfg(feature = "3d")]
            lighting_surface: None,
            path: path.clone(),
            fill: Fill::Solid(Color::rgba(1.0, 0.0, 0.0, 1.0)),
            material: Material::default(),
            light_mask: 0,
            transform: Transform2D::identity(),
            projection: None,
            opacity: 1.0,
            kind,
            geometry_signature,
            draw_range: DrawRange::enabled(0.0, 0.5),
            smoothing,
        };

        assert_ne!(unsmoothed, smoothed);
        assert_eq!(
            hash_vector_primitives(&[make_op(PathSmoothing::None, unsmoothed)]),
            hash_vector_primitives(&[make_op(PathSmoothing::Strong, smoothed)])
        );
    }
}
