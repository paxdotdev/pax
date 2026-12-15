//! Opaque retained meshes share the canvas stencil but resolve mutual depth on GPU.
use super::data::{GpuGradient, GpuMaterial};
use bytemuck::{Pod, Zeroable};
use pax_runtime_api::mesh3::{ConvexMesh, MeshTopology};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    // Profile-span index for GPU deformation, section scale for CPU-baked positions.
    section: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Uniform {
    pub world: [[f32; 4]; 4],
    pub surface: [[f32; 4]; 4],
    pub camera_clip: [[f32; 4]; 2],
    pub normal: [[f32; 4]; 3],
    pub color: [f32; 4],
    pub material: GpuMaterial,
    pub lights: [u32; 4],
    pub profile: [[f32; 4]; 8],
}

struct Geometry {
    // The address is the cache key. Keep it alive while an encoded draw can use the buffers.
    _topology: Rc<MeshTopology>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}
// The array also appears in solid.wgsl and fits a minimum-sized uniform binding.
const PAGE_SIZE: usize = 32;
const _: () = assert!(PAGE_SIZE * std::mem::size_of::<Uniform>() <= 16 * 1024);
const _: () = assert!(PAGE_SIZE * std::mem::size_of::<GpuGradient>() <= 16 * 1024);

pub(crate) struct InstancePage {
    instances: Records<Uniform>,
    gradients: Records<GpuGradient>,
    bind_group: wgpu::BindGroup,
}

// The two tables share instance slots. A profile animation uploads only its pose
// records; a color-stop animation can update just the corresponding paint records.
struct Records<T> {
    buffer: wgpu::Buffer,
    values: RefCell<[T; PAGE_SIZE]>,
    dirty: Cell<u32>,
}

pub(crate) struct DepthRange {
    values: [f32; 4],
    bind_group: wgpu::BindGroup,
}

pub(crate) struct Resource {
    depth: Rc<DepthRange>,
    geometry: Rc<Geometry>,
    page: Rc<InstancePage>,
    slot: u32,
}

impl Resource {
    pub(crate) fn followed_by(&self, count: u32, next: &Self) -> bool {
        self.slot + count == next.slot
            && Rc::ptr_eq(&self.page, &next.page)
            && Rc::ptr_eq(&self.geometry, &next.geometry)
            && Rc::ptr_eq(&self.depth, &next.depth)
    }

    pub(crate) fn set_depth_range(&mut self, depth: &Rc<DepthRange>) {
        if !Rc::ptr_eq(&self.depth, depth) {
            self.depth = depth.clone();
        }
    }

    pub(crate) fn stage(
        &self,
        value: Uniform,
        gradient: Option<&GpuGradient>,
        pages: &mut Vec<Rc<InstancePage>>,
    ) -> bool {
        let was_clean =
            self.page.instances.dirty.get() == 0 && self.page.gradients.dirty.get() == 0;
        let pose_changed = self.page.instances.stage(self.slot, &value);
        let paint_changed = gradient.is_some_and(|g| self.page.gradients.stage(self.slot, g));
        if was_clean && (pose_changed || paint_changed) {
            pages.push(self.page.clone());
        }
        pose_changed || paint_changed
    }
}

impl<T: Pod> Records<T> {
    fn new(device: &wgpu::Device, label: &str) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<[T; PAGE_SIZE]>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            values: RefCell::new([T::zeroed(); PAGE_SIZE]),
            dirty: Cell::new(0),
        }
    }

    fn stage(&self, slot: u32, value: &T) -> bool {
        let mut records = self.values.borrow_mut();
        let current = &mut records[slot as usize];
        if bytemuck::bytes_of(current) == bytemuck::bytes_of(value) {
            return false;
        }
        *current = *value;
        self.dirty.set(self.dirty.get() | (1u32 << slot));
        true
    }

    fn upload(&self, queue: &wgpu::Queue) {
        let mut dirty = self.dirty.replace(0);
        let records = self.values.borrow();
        while dirty != 0 {
            let start = dirty.trailing_zeros();
            let count = (dirty >> start).trailing_ones();
            let end = start + count;
            queue.write_buffer(
                &self.buffer,
                start as u64 * std::mem::size_of::<T>() as u64,
                bytemuck::cast_slice(&records[start as usize..end as usize]),
            );
            dirty &= u32::MAX.checked_shl(end).unwrap_or(0);
        }
    }
}

pub(super) struct PipelineResources {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    depth_layout: wgpu::BindGroupLayout,
}

impl PipelineResources {
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat, samples: u32) -> Self {
        let source = [
            include_str!("scene_lighting.wgsl"),
            include_str!("lighting.wgsl"),
            include_str!("gradient_stops.wgsl"),
            include_str!("solid.wgsl"),
        ]
        .join("\n");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("opaque solid"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("solid uniforms"),
            entries: &(0..4)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect::<Vec<_>>(),
        });
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("solid depth range"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("solid"),
            bind_group_layouts: &[&layout, &depth_layout],
            immediate_size: 0,
        });
        let face = wgpu::StencilFaceState {
            compare: wgpu::CompareFunction::Equal,
            fail_op: wgpu::StencilOperation::Keep,
            depth_fail_op: wgpu::StencilOperation::Keep,
            pass_op: wgpu::StencilOperation::Keep,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("opaque solid depth"), layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
            }] },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: super::STENCIL_FORMAT, depth_write_enabled: true, depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState { front: face, back: face, read_mask: !0, write_mask: 0 }, bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: samples, ..Default::default() }, multiview_mask: None, cache: None,
        });
        Self {
            pipeline,
            layout,
            depth_layout,
        }
    }
}

pub(crate) struct Renderer {
    resources: Rc<PipelineResources>,
    geometry: HashMap<usize, Weak<Geometry>>,
    page: Weak<InstancePage>,
    next_slot: u32,
}

impl Renderer {
    fn new(resources: Rc<PipelineResources>) -> Self {
        Self {
            resources,
            geometry: HashMap::new(),
            page: Weak::new(),
            next_slot: 0,
        }
    }

    pub fn resource(
        &mut self,
        device: &wgpu::Device,
        globals: &wgpu::Buffer,
        lighting: &wgpu::Buffer,
        mesh: &Rc<ConvexMesh>,
        depth: &Rc<DepthRange>,
    ) -> (Resource, usize) {
        self.geometry.retain(|_, weak| weak.strong_count() != 0);
        let topology = mesh.topology();
        let key = Rc::as_ptr(topology) as usize;
        let mut uploaded = 0;
        let geometry = self
            .geometry
            .get(&key)
            .and_then(Weak::upgrade)
            .unwrap_or_else(|| {
                let vertices: Vec<_> = topology
                    .vertices()
                    .iter()
                    .enumerate()
                    .map(|(i, v)| Vertex {
                        position: v.position,
                        normal: v.normal,
                        section: [
                            v.uv[1],
                            topology.baked_section_scales().map_or(1., |s| s[i]),
                        ],
                    })
                    .collect();
                let vb = bytemuck::cast_slice(&vertices);
                let ib = bytemuck::cast_slice(mesh.indices());
                uploaded = vb.len() + ib.len();
                let geometry = Rc::new(Geometry {
                    _topology: topology.clone(),
                    vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("solid vertices"),
                        contents: vb,
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
                    indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("solid indices"),
                        contents: ib,
                        usage: wgpu::BufferUsages::INDEX,
                    }),
                    count: mesh.indices().len() as u32,
                });
                self.geometry.insert(key, Rc::downgrade(&geometry));
                geometry
            });
        // Assign slots monotonically so an encoded draw can never see a slot
        // recycled for another owner before its command buffer is submitted.
        let page = self
            .page
            .upgrade()
            .filter(|_| self.next_slot < PAGE_SIZE as u32)
            .unwrap_or_else(|| {
                let instances = Records::new(device, "solid instances");
                let gradients = Records::new(device, "solid section gradients");
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("solid instances"),
                    layout: &self.resources.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: globals.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: lighting.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: instances.buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: gradients.buffer.as_entire_binding(),
                        },
                    ],
                });
                let page = Rc::new(InstancePage {
                    instances,
                    gradients,
                    bind_group,
                });
                self.page = Rc::downgrade(&page);
                self.next_slot = 0;
                page
            });
        let slot = self.next_slot;
        self.next_slot += 1;
        (
            Resource {
                geometry,
                page,
                slot,
                depth: depth.clone(),
            },
            uploaded,
        )
    }

    pub fn draw<'a>(
        &'a self,
        resource: &'a Resource,
        count: u32,
        alpha_mask: &'a wgpu::BindGroup,
        pass: &mut wgpu::RenderPass<'a>,
    ) {
        pass.set_pipeline(&self.resources.pipeline);
        pass.set_bind_group(0, &resource.page.bind_group, &[]);
        pass.set_bind_group(1, &resource.depth.bind_group, &[]);
        pass.set_vertex_buffer(0, resource.geometry.vertices.slice(..));
        pass.set_index_buffer(
            resource.geometry.indices.slice(..),
            wgpu::IndexFormat::Uint32,
        );
        pass.draw_indexed(
            0..resource.geometry.count,
            0,
            resource.slot..resource.slot + count,
        );
        // Subsequent vectors in the same clipped run use its alpha mask at group 1.
        pass.set_bind_group(1, alpha_mask, &[]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn solid_shader_matches_uniform_layout() {
        let source = [
            include_str!("scene_lighting.wgsl"),
            include_str!("lighting.wgsl"),
            include_str!("gradient_stops.wgsl"),
            include_str!("solid.wgsl"),
        ]
        .join("\n");
        let module = naga::front::wgsl::parse_str(&source).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
        for (name, host_stride) in [
            ("solids", std::mem::size_of::<super::Uniform>()),
            (
                "section_gradients",
                std::mem::size_of::<super::GpuGradient>(),
            ),
        ] {
            let (_, table) = module
                .global_variables
                .iter()
                .find(|(_, v)| v.name.as_deref() == Some(name))
                .unwrap();
            let naga::TypeInner::Array {
                size: naga::ArraySize::Constant(count),
                stride,
                ..
            } = module.types[table.ty].inner
            else {
                panic!("expected an instance table for {name}");
            };
            assert_eq!(count.get() as usize, super::PAGE_SIZE);
            assert_eq!(stride as usize, host_stride, "{name}");
        }
    }
}

impl super::RenderBackend<'_> {
    pub(crate) fn solid_depth_range(
        &mut self,
        existing: Option<&Resource>,
        values: [f32; 4],
    ) -> Rc<DepthRange> {
        if let Some(resource) = existing.filter(|r| r.depth.values == values) {
            return resource.depth.clone();
        }
        let renderer = self.solid_renderer.get_or_insert_with(|| {
            Renderer::new(
                self.context
                    .solid_pipeline_resources(super::VectorPipelineKey {
                        format: self.surface_config.format,
                        sample_count: self.sample_count,
                    }),
            )
        });
        // Encoded captures can still refer to a previous domain's mapping.
        // Each distinct range stays immutable for the draws that reference it.
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("solid depth range"),
                contents: bytemuck::bytes_of(&values),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("solid depth range"),
            layout: &renderer.resources.depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Rc::new(DepthRange { values, bind_group })
    }

    pub(crate) fn create_solid(
        &mut self,
        mesh: &Rc<ConvexMesh>,
        depth: &Rc<DepthRange>,
    ) -> (Resource, usize) {
        self.solid_renderer
            .as_mut()
            .expect("prepared solid depth range")
            .resource(
                &self.device,
                &self.globals_buffer,
                &self.lighting_buffer,
                mesh,
                depth,
            )
    }
    pub(crate) fn upload_solid_instances(&self, pages: Vec<Rc<InstancePage>>) {
        for page in pages {
            page.instances.upload(&self.queue);
            page.gradients.upload(&self.queue);
        }
    }

    pub(crate) fn clear_solid_depth(&mut self) {
        // A mirrored scene draws each segment twice against one depth buffer.
        // Clear once before those segments. Ordinary scenes clear on their draw.
        if !self.should_render_capture_target() {
            return;
        }
        let stencil_load = self.retained_stencil_load_op();
        let mut encoder = self.take_retained_encoder();
        let view = self.stencil_renderer.stencil_view_clone();
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("opaque solid depth clear"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: stencil_load,
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.retained_encoder = Some(encoder);
    }
}
