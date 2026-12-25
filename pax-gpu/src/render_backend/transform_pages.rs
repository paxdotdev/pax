use super::data::{GpuPrimitive, GpuTransform, GpuVertex};
use lyon::tessellation::VertexBuffers;
use std::cell::OnceCell;
use std::ops::Range;
use wgpu::util::DeviceExt;

// Keep this in sync with transform_2d.wgsl and transform_3d.wgsl. Each binding is at most 15 KiB,
// independent of scene size, and requires no storage-buffer features.
#[cfg(feature = "3d")]
pub(super) const TRANSFORMS_PER_PAGE: usize = 80;
#[cfg(not(feature = "3d"))]
pub(super) const TRANSFORMS_PER_PAGE: usize = 480;

pub(super) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Transform page layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(
                    (TRANSFORMS_PER_PAGE * std::mem::size_of::<GpuTransform>()) as u64,
                ),
            },
            count: None,
        }],
    })
}

pub(super) fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Transform page"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

struct ResidentPage {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

struct Page {
    label: &'static str,
    resident: OnceCell<ResidentPage>,
    values: Vec<GpuTransform>,
}

impl Page {
    fn pending(label: &'static str) -> Self {
        Self {
            label,
            resident: OnceCell::new(),
            values: Vec::new(),
        }
    }
}

pub(super) struct TransformPages {
    layout: wgpu::BindGroupLayout,
    pages: Vec<Page>,
}

impl TransformPages {
    pub(super) fn new(layout: wgpu::BindGroupLayout) -> Self {
        Self {
            layout,
            pages: Vec::new(),
        }
    }

    pub(super) fn clips(
        device: &wgpu::Device,
        layout: wgpu::BindGroupLayout,
        buffer: Option<&wgpu::Buffer>,
    ) -> Self {
        // Clip slot zero is valid before the first arena update. A standalone
        // stencil renderer can also start with caller-supplied transforms.
        let mut first = Page::pending("Clip Transform Buffer");
        if let Some(buffer) = buffer {
            first.resident = OnceCell::from(ResidentPage {
                buffer: buffer.clone(),
                bind_group: bind_group(device, &layout, buffer),
            });
        }
        Self {
            layout,
            pages: vec![first],
        }
    }

    pub(super) fn update(&mut self, queue: &wgpu::Queue, transforms: &[GpuTransform]) {
        // Keep the latest values for every page. A tile can receive transforms
        // for the whole scene and draw only a few pages, or just a clear.
        for (index, chunk) in transforms.chunks(TRANSFORMS_PER_PAGE).enumerate() {
            if index == self.pages.len() {
                self.pages.push(Page::pending("Scene transform page"));
            }
            let page = &mut self.pages[index];
            let bytes: &[u8] = bytemuck::cast_slice(chunk);
            if page.values.len() < chunk.len()
                || bytes != bytemuck::cast_slice::<_, u8>(&page.values[..chunk.len()])
            {
                // A resident page keeps its bindings. As with any queue write,
                // draws needing the old values must already be submitted.
                if let Some(gpu) = page.resident.get() {
                    queue.write_buffer(&gpu.buffer, 0, bytes);
                }
                page.values
                    .resize(TRANSFORMS_PER_PAGE, GpuTransform::default());
                page.values[..chunk.len()].copy_from_slice(chunk);
            }
        }
    }

    pub(super) fn bind_group(&self, device: &wgpu::Device, page: usize) -> &wgpu::BindGroup {
        let page = &self.pages[page];
        let gpu = page.resident.get_or_init(|| {
            let defaults;
            let values = if page.values.is_empty() {
                defaults = vec![GpuTransform::default(); TRANSFORMS_PER_PAGE];
                &defaults
            } else {
                &page.values
            };
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(page.label),
                contents: bytemuck::cast_slice(values),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let bind_group = bind_group(device, &self.layout, &buffer);
            ResidentPage { buffer, bind_group }
        });
        &gpu.bind_group
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn resident_pages(&self) -> Vec<usize> {
        self.pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.resident.get().map(|_| i))
            .collect()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct TransformRun {
    pub page: usize,
    pub indices: Range<u32>,
}

pub(super) fn transform_runs(
    geometry: &VertexBuffers<GpuVertex, u16>,
    primitives: &[GpuPrimitive],
) -> Vec<TransformRun> {
    let mut runs: Vec<TransformRun> = Vec::new();
    // Tessellation assigns every vertex of a triangle to the same primitive. Only
    // split index ranges; copying or reordering geometry would break retained reuse
    // or painter order. Identity triangles can use the preceding page.
    for (triangle, indices) in geometry.indices.chunks_exact(3).enumerate() {
        let primitive = &primitives[geometry.vertices[indices[0] as usize].prim_id as usize];
        let page = if primitive.transform_id == 0 {
            runs.last().map_or(0, |run| run.page)
        } else {
            primitive.transform_id as usize / TRANSFORMS_PER_PAGE
        };
        let start = triangle as u32 * 3;
        if let Some(run) = runs.last_mut().filter(|run| run.page == page) {
            run.indices.end = start + 3;
        } else {
            runs.push(TransformRun {
                page,
                indices: start..start + 3,
            });
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_runs_preserve_painter_order_and_identity_across_boundaries() {
        let p = TRANSFORMS_PER_PAGE as u32;
        let ids = [p - 1, p, 0, 2 * p - 1, 2 * p, p - 1];
        let mut geometry = VertexBuffers::new();
        let mut primitives = Vec::new();
        for (prim_id, transform_id) in ids.into_iter().enumerate() {
            geometry.vertices.push(GpuVertex {
                prim_id: prim_id as u32,
                ..GpuVertex::default()
            });
            geometry.indices.extend([prim_id as u16; 3]);
            primitives.push(GpuPrimitive {
                transform_id,
                ..GpuPrimitive::default()
            });
        }
        assert_eq!(
            transform_runs(&geometry, &primitives),
            vec![
                TransformRun {
                    page: 0,
                    indices: 0..3
                },
                TransformRun {
                    page: 1,
                    indices: 3..12
                },
                TransformRun {
                    page: 2,
                    indices: 12..15
                },
                TransformRun {
                    page: 0,
                    indices: 15..18
                },
            ]
        );
        assert!(TRANSFORMS_PER_PAGE * std::mem::size_of::<GpuTransform>() <= 16 * 1024);
    }
}
