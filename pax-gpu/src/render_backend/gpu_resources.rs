use super::attachments::{Attachment, AttachmentUses};

pub(super) fn create_multisampled_framebuffer(
    device: &wgpu::Device,
    destination: &wgpu::Texture,
    sample_count: u32,
    uses: &AttachmentUses,
) -> Attachment {
    let multisampled_frame_descriptor = &wgpu::TextureDescriptor {
        label: Some("Multisampled frame descriptor"),
        size: destination.size(),
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: destination.format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[destination.format()],
    };

    let texture = device.create_texture(multisampled_frame_descriptor);
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Attachment::new(texture, view, uses)
}
