use super::{buffer_accounting, OrderedUploads};
use wgpu::{util::DeviceExt, Buffer, BufferUsages, Device};

// Tiles can share a retained resource. Each binding and partial update
// must stay within its own range of that resource's allocation.
pub(super) struct VectorBuffer {
    pub(super) buffer: Buffer,
    offset: u64,
    size: u64,
}

impl VectorBuffer {
    pub(super) fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(self.offset..self.offset + self.size)
    }

    pub(super) fn binding(&self) -> wgpu::BindingResource<'_> {
        self.bank(0, self.size)
    }

    pub(super) fn bank(&self, index: u64, size: u64) -> wgpu::BindingResource<'_> {
        debug_assert!((index + 1) * size <= self.size);
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.buffer,
            offset: self.offset + index * size,
            size: wgpu::BufferSize::new(size),
        })
    }

    pub(super) fn update(
        &self,
        uploads: &mut OrderedUploads,
        encoder: &mut wgpu::CommandEncoder,
        bytes: &[u8],
    ) {
        assert!(bytes.len() as u64 <= self.size);
        uploads.write_at(encoder, &self.buffer, self.offset, bytes);
    }
}

// Put both uniform banks and the color table first, then storage, then
// geometry. The existing table sizes provide 256-byte alignment without
// padding, including for compact vectors. Never increase the cache charge
// or reduce a binding's capacity just to use a combined allocation.
pub(super) fn allocate(
    device: &Device,
    backend: wgpu::Backend,
    packed_limit: u64,
    parts: [(&str, BufferUsages, &[u8]); 6],
) -> ([VectorBuffer; 6], u64, u64) {
    let size = parts.iter().map(|(_, _, data)| data.len() as u64).sum();
    if size <= packed_limit && size != 0 && can_pack(&parts) {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Retained vector data"),
            size,
            usage: parts
                .iter()
                .fold(BufferUsages::COPY_DST, |all, part| all | part.1),
            mapped_at_creation: true,
        });
        let mut dst = buffer.slice(..).get_mapped_range_mut();
        let mut start = 0;
        let ranges = parts.map(|(_, _, data)| {
            let end = start + data.len();
            dst[start..end].copy_from_slice(data);
            let offset = start as u64;
            start = end;
            VectorBuffer {
                buffer: buffer.clone(),
                offset,
                size: data.len() as u64,
            }
        });
        drop(dst);
        buffer.unmap();
        return (ranges, size, size);
    }
    let ranges = parts.map(|(label, usage, contents)| {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents,
            usage: usage | BufferUsages::COPY_DST,
        });
        VectorBuffer {
            buffer,
            offset: 0,
            size: contents.len() as u64,
        }
    });
    let charge = buffer_accounting::retained_buffer_cache_bytes(
        backend,
        size,
        ranges.iter().map(|r| (r.buffer.size(), r.buffer.usage())),
    );
    (ranges, size, charge)
}

fn can_pack(parts: &[(&str, BufferUsages, &[u8]); 6]) -> bool {
    let mut offset = 0;
    for (_, usage, data) in parts {
        let size = data.len() as u64;
        if size % wgpu::COPY_BUFFER_ALIGNMENT != 0
            || (usage.intersects(BufferUsages::UNIFORM | BufferUsages::STORAGE)
                && offset % 256 != 0)
        {
            return false;
        }
        offset += size;
    }
    true
}

#[test]
fn packing_keeps_bindings_aligned_even_without_drawable_geometry() {
    use super::{data::GpuColor, VectorUniformCapacity};
    use BufferUsages as U;
    for tier in [VectorUniformCapacity::Compact, VectorUniformCapacity::Full] {
        let primitives = vec![0; tier.primitive_bank_bytes() as usize * 2];
        let colors = vec![0; tier.entries() * std::mem::size_of::<GpuColor>()];
        let materials = vec![0; tier.material_bank_bytes() as usize * 2];
        let mut parts: [(&str, BufferUsages, &[u8]); 6] = [
            ("primitive", U::UNIFORM, &primitives),
            ("color", U::UNIFORM, &colors),
            ("material", U::UNIFORM, &materials),
            ("gradient", U::STORAGE, &[0; 256]),
            ("vertex", U::VERTEX, &[]),
            ("index", U::INDEX, &[]),
        ];
        assert!(can_pack(&parts));
        parts[4].2 = &[0; 32];
        parts[5].2 = &[0; 16];
        assert!(can_pack(&parts));
        parts[2].2 = &materials[4..];
        assert!(!can_pack(&parts), "storage would begin four bytes early");
    }
}
