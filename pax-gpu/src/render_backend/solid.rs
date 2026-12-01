//! Opaque retained meshes share the canvas stencil but resolve mutual depth on GPU.
use super::data::GpuMaterial;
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
    uv: [f32; 2],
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

pub(crate) struct InstancePage {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    records: RefCell<[Uniform; PAGE_SIZE]>,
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

    pub(crate) fn stage(&self, value: Uniform, pages: &mut Vec<Rc<InstancePage>>) -> bool {
        let mut records = self.page.records.borrow_mut();
        let current = &mut records[self.slot as usize];
        if bytemuck::bytes_of(current) == bytemuck::bytes_of(&value) {
            return false;
        }
        *current = value;
        let dirty = self.page.dirty.get();
        if dirty == 0 {
            pages.push(self.page.clone());
        }
        self.page.dirty.set(dirty | (1u32 << self.slot));
        true
    }
}

impl InstancePage {
    fn upload(&self, queue: &wgpu::Queue) {
        let mut dirty = self.dirty.replace(0);
        let records = self.records.borrow();
        while dirty != 0 {
            let start = dirty.trailing_zeros();
            let count = (dirty >> start).trailing_ones();
            let end = start + count;
            queue.write_buffer(
                &self.buffer,
                start as u64 * std::mem::size_of::<Uniform>() as u64,
                bytemuck::cast_slice(&records[start as usize..end as usize]),
            );
            dirty &= u32::MAX.checked_shl(end).unwrap_or(0);
        }
    }
}

pub(crate) struct Renderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    depth_layout: wgpu::BindGroupLayout,
    geometry: HashMap<usize, Weak<Geometry>>,
    page: Weak<InstancePage>,
    next_slot: u32,
}

impl Renderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, samples: u32) -> Self {
        let source = [
            include_str!("scene_lighting.wgsl"),
            include_str!("lighting.wgsl"),
            include_str!("solid.wgsl"),
        ]
        .join("\n");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("opaque solid"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("solid uniforms"),
            entries: &(0..3)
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
                    .map(|v| Vertex {
                        position: v.position,
                        normal: v.normal,
                        uv: v.uv,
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
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("solid instances"),
                    size: std::mem::size_of::<[Uniform; PAGE_SIZE]>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("solid instances"),
                    layout: &self.layout,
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
                            resource: buffer.as_entire_binding(),
                        },
                    ],
                });
                let page = Rc::new(InstancePage {
                    buffer,
                    bind_group,
                    records: RefCell::new([Uniform::zeroed(); PAGE_SIZE]),
                    dirty: Cell::new(0),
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
        pass.set_pipeline(&self.pipeline);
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
        let ty = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some("Solid"))
            .unwrap()
            .1;
        let naga::TypeInner::Struct { span, .. } = ty.inner else {
            panic!()
        };
        assert_eq!(span as usize, std::mem::size_of::<super::Uniform>());
        let (_, solids) = module
            .global_variables
            .iter()
            .find(|(_, v)| v.name.as_deref() == Some("solids"))
            .unwrap();
        let naga::TypeInner::Array {
            size: naga::ArraySize::Constant(count),
            stride,
            ..
        } = module.types[solids.ty].inner
        else {
            panic!("expected solid instance array")
        };
        assert_eq!(count.get() as usize, super::PAGE_SIZE);
        assert_eq!(stride, span);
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
            Renderer::new(&self.device, self.surface_config.format, self.sample_count)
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
            layout: &renderer.depth_layout,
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
            page.upload(&self.queue);
        }
    }
    pub(crate) fn clear_solid_depth(&mut self) {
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
                        load: wgpu::LoadOp::Load,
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
