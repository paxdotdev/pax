use pax_message::ImageDataArgs;
use pax_runtime::{api::RenderContext, ExpandedNodeIdentifier, PaxEngine};

pub(crate) enum ImageUpdate<'a> {
    Refresh,
    CacheHit(&'a mut dyn RenderContext),
}

pub(crate) fn complete_image_load(
    engine: &PaxEngine,
    renderer: &mut dyn RenderContext,
    args: &ImageDataArgs,
    rgba: &[u8],
) {
    renderer.load_image(&args.path, rgba, args.width, args.height);
    wake_image_nodes(engine, &[args.id], ImageUpdate::Refresh);
}

pub(crate) fn wake_image_nodes(engine: &PaxEngine, ids: &[u32], mut update: ImageUpdate<'_>) {
    // Loading only updates the renderer's resource cache. A pending Image may
    // still be node-dirty after its first render, but the layer has gone idle.
    // Wake both gates, using the node's current layer rather than its old load
    // location. A late response may populate the cache after its node unmounts.
    for &id in ids {
        if let Some(node) = engine.get_expanded_node(ExpandedNodeIdentifier(id)) {
            let layer = node.occlusion.get().render_layer_id;
            if let ImageUpdate::CacheHit(renderer) = &mut update {
                // The cache-hit microtask can run after the first successful
                // draw. A culled node can also be clean, so require a retained
                // drawing on this layer. Render sources dirty their owner.
                if !node.is_render_source()
                    && !engine.runtime_context.is_canvas_node_dirty(&node.id)
                    && renderer
                        .missing_surface_drawings(layer, &[id])
                        .is_some_and(|missing| missing.is_empty())
                {
                    continue;
                }
            }
            engine.runtime_context.mark_canvas_node_dirty(node.id);
            engine.runtime_context.set_canvas_dirty(layer);
        }
    }
}

#[cfg(test)]
mod tests;
