use super::{Vertex, VertexBuffers};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

const MAX_ENTRIES: usize = 32;
const MAX_BYTES: usize = 1024;

// Keep only small immutable uploads across tile reassignments. Each entry
// holds at most 1 KiB of packed geometry and a matching CPU key. Eviction
// drops just this handle; a tile still owns the buffer until its last pop.
#[derive(Clone)]
pub(super) struct RecentGeometry<T>(Rc<RefCell<VecDeque<Entry<T>>>>);

struct Entry<T> {
    vertices: Box<[u8]>,
    indices: Box<[u16]>,
    buffer: T,
}

impl<T: Clone> RecentGeometry<T> {
    pub(super) fn new() -> Self {
        Self(Rc::new(RefCell::new(VecDeque::new())))
    }

    pub(super) fn get_or_upload<I: Copy + Into<u32>>(
        &self,
        geometry: &VertexBuffers<Vertex, I>,
        upload: impl FnOnce() -> T,
    ) -> T {
        let vertices: &[u8] = bytemuck::cast_slice(&geometry.vertices);
        let indices = &geometry.indices;
        // Eligible meshes always use the compact u16 GPU format. The cap
        // includes final alignment since it is a multiple of four.
        if vertices.is_empty()
            || indices.is_empty()
            || vertices.len() > MAX_BYTES
            || indices.len() > (MAX_BYTES - vertices.len()) / std::mem::size_of::<u16>()
        {
            return upload();
        }

        // Clip IDs recycle, and signatures are supplied by each renderer.
        // Match both ranges exactly, independent of placement and scissor.
        let mut entries = self.0.borrow_mut();
        if let Some(index) = entries.iter().rposition(|entry| {
            entry.indices.len() == indices.len()
                && entry.vertices.as_ref() == vertices
                && entry
                    .indices
                    .iter()
                    .copied()
                    .map(u32::from)
                    .eq(indices.iter().copied().map(Into::<u32>::into))
        }) {
            let entry = entries.remove(index).unwrap();
            let buffer = entry.buffer.clone();
            entries.push_back(entry);
            return buffer;
        }
        drop(entries);

        let buffer = upload();
        let Ok(indices) = indices
            .iter()
            .copied()
            .map(Into::<u32>::into)
            .map(u16::try_from)
            .collect::<Result<Box<[_]>, _>>()
        else {
            return buffer;
        };
        let mut entries = self.0.borrow_mut();
        if entries.len() == MAX_ENTRIES {
            entries.pop_front();
        }
        entries.push_back(Entry {
            vertices: vertices.into(),
            indices,
            buffer: buffer.clone(),
        });
        buffer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle(x: f32) -> VertexBuffers<Vertex, u32> {
        VertexBuffers {
            vertices: [[x, 0.], [x + 1., 0.], [x, 1.]]
                .map(|position| Vertex { position })
                .to_vec(),
            indices: vec![0, 1, 2],
        }
    }

    #[test]
    fn only_identical_meshes_in_sibling_tiles_reuse_uploads() {
        let tile = RecentGeometry::new();
        let sibling = tile.clone();
        let other_device = RecentGeometry::new();
        assert_eq!(tile.get_or_upload(&triangle(0.), || 1), 1);
        assert_eq!(sibling.get_or_upload(&triangle(0.), || 2), 1);
        assert_eq!(other_device.get_or_upload(&triangle(0.), || 3), 3);
        let mut changed = triangle(0.);
        changed.vertices[1].position[0] += 1.;
        assert_eq!(sibling.get_or_upload(&changed, || 4), 4);
        changed = triangle(0.);
        changed.indices.swap(1, 2);
        assert_eq!(sibling.get_or_upload(&changed, || 5), 5);
        assert_eq!(tile.get_or_upload(&triangle(0.), || 6), 1);
    }

    #[test]
    fn eviction_keeps_recent_hits_and_live_tile_handles() {
        let cache = RecentGeometry::new();
        let get = |i: usize| cache.get_or_upload(&triangle(i as f32), || Rc::new(i));
        let first = get(0);
        let second = get(1);
        for i in 2..MAX_ENTRIES {
            get(i);
        }
        assert!(Rc::ptr_eq(&first, &get(0)));
        get(MAX_ENTRIES);
        assert!(Rc::ptr_eq(&first, &get(0)));
        assert_eq!(Rc::strong_count(&second), 1);
        assert!(!Rc::ptr_eq(&second, &get(1)));
        assert_eq!(*second, 1);
    }

    #[test]
    fn packed_size_bounds_retention_and_empty_clips_bypass_it() {
        let cache = RecentGeometry::new();
        let mut mesh = triangle(0.);
        mesh.vertices.resize(125, mesh.vertices[0]);
        mesh.indices = [0, 1, 2].repeat(4);
        // 125 positions and 12 compact indices occupy exactly 1 KiB.
        assert_eq!(cache.get_or_upload(&mesh, || 1), 1);
        assert_eq!(cache.get_or_upload(&mesh, || 2), 1);
        mesh.indices.extend([0, 1, 2]);
        assert_eq!(cache.get_or_upload(&mesh, || 3), 3);
        assert_eq!(cache.get_or_upload(&mesh, || 4), 4);
        mesh.indices.clear();
        assert_eq!(cache.get_or_upload(&mesh, || 5), 5);
        assert_eq!(cache.get_or_upload(&mesh, || 6), 6);
    }
}
