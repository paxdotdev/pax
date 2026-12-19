//! Geometry and transient layout overrides for a mounted designtime guest.
use super::{identity, ExpandedNode, PaxManifest, RuntimeContext};
use crate::api::{CommonProperties, Rotation, Size};
use crate::layout::{apply_container_frame, apply_padding_frame, TransformAndBounds};
use kurbo::{Affine, Point};
use pax_message::scene::{
    SceneGeometry, SceneHitTest, SceneQuad as Quad, SceneRow, TransformPreview,
};
use std::rc::{Rc, Weak};

fn corners(map: Affine, (w, h): (f64, f64)) -> Option<Quad> {
    let q = [(0., 0.), (w, 0.), (w, h), (0., h)].map(|p| {
        let v = map * Point::from(p);
        [v.x, v.y]
    });
    q.iter().flatten().all(|v| v.is_finite()).then_some(q)
}

fn projection(ctx: &RuntimeContext, node: &ExpandedNode) -> Option<Affine> {
    ctx.presented_projection_for_node(node)?
        .mapping()
        .as_affine()
}

pub(super) fn hierarchy(
    ctx: &RuntimeContext,
    scope: &Rc<ExpandedNode>,
    manifest: &PaxManifest,
    include_geometry: bool,
) -> Vec<SceneRow> {
    // Look only at mounted children. Forcing expansion while inspecting a
    // partially mounted tree can block startup. Walk through slots and control
    // flow, keeping the caller's children but hiding a callee's implementation.
    let mut stack = vec![(scope.clone(), 0)];
    let mut rows = Vec::new();
    while let Some((node, mut depth)) = stack.pop() {
        if node.attached.get() == 0 {
            continue;
        }
        if node
            .containing_component
            .upgrade()
            .is_some_and(|owner| owner.id == scope.id)
            && super::in_scope(node.clone(), scope, manifest).is_some_and(|n| n.id == node.id)
        {
            let (quad, hit_test) = if include_geometry {
                let instance = node.instance_node.borrow();
                let flags = instance.base().flags();
                let hit_test = SceneHitTest {
                    is_component: flags.is_component,
                    invisible_to_raycasting: flags.invisible_to_raycasting,
                    raycastable_override: node.get_common_properties().borrow()._raycastable.get(),
                };
                let quad = projection(ctx, &node)
                    .and_then(|a| corners(a, node.transform_and_bounds.get().bounds));
                (quad, Some(hit_test))
            } else {
                (None, None)
            };
            rows.push(SceneRow {
                node: identity(&node, manifest),
                depth,
                quad,
                hit_test,
            });
            depth += 1;
        }
        stack.extend(
            node.current_attached_children()
                .into_iter()
                .rev()
                .map(|n| (n, depth)),
        );
    }
    rows
}

fn parts(size: Size) -> [f64; 2] {
    match size {
        Size::Pixels(v) => [v.to_float(), 0.],
        Size::Percent(v) => [0., v.to_float()],
        Size::Combined(px, pct) => [px.to_float(), pct.to_float()],
    }
}

pub(super) fn geometry(ctx: &RuntimeContext, node: &ExpandedNode) -> Option<SceneGeometry> {
    let parent = node.render_parent_node()?;
    let p = parent.get_common_properties();
    let p = p.borrow();
    let frame = apply_container_frame(
        apply_padding_frame(
            TransformAndBounds {
                transform: Default::default(),
                bounds: parent.layout_bounds.get(),
            },
            p.padding_x.get(),
            p.padding_y.get(),
        ),
        node.container_frame.frame().get(),
    );
    let cp = node.get_common_properties();
    let cp = cp.borrow();
    // An additional transform chain can have independent anchors. Don't guess
    // its inverse when rewriting the common layout properties.
    if cp.transform.get().is_some() {
        return None;
    }
    let map = projection(ctx, node)?;
    #[cfg(not(feature = "3d"))]
    let parent_map =
        map * Affine::new(node.local_transform_and_bounds.get().transform.coeffs()).inverse();
    #[cfg(feature = "3d")]
    let parent_map = {
        use pax_runtime_api::math::{Transform3, Vector3};
        // Positions are authored in the parent's plane at the child's depth.
        // Undoing just the 2D layout would leave the child's X/Y rotations in
        // that plane, reversing the drag direction on a back-facing surface.
        let z = cp.z.get().unwrap_or_default().to_float();
        let plane = parent
            .spatial_geometry
            .get()
            .append_local(Transform3::translate(Vector3::new(0., 0., z)), frame.bounds);
        crate::visibility::PresentationInputs {
            geometry: plane,
            view: node.presentation_view.get(),
            scroll: node.scroll_state.get().inherited.world,
        }
        .project()?
        .mapping()
        .as_affine()?
    };
    let parent_map = parent_map * Affine::new(frame.transform.coeffs());
    let bounds = node.transform_and_bounds.get().bounds;
    let [x, y, width, height] = [cp.x.get(), cp.y.get(), cp.width.get(), cp.height.get()];
    let rotate = cp.rotate.get().unwrap_or_default();
    Some(SceneGeometry {
        quad: corners(map, bounds)?,
        parent_quad: corners(parent_map, frame.bounds)?,
        bounds: bounds.into(),
        parent_bounds: frame.bounds.into(),
        x: x.map(parts),
        y: y.map(parts),
        width: width.map(parts),
        height: height.map(parts),
        anchor_x: cp.anchor_x.get().map(parts),
        anchor_y: cp.anchor_y.get().map(parts),
        percent: [x, y, width, height].map(|s| matches!(s, Some(Size::Percent(_)))),
        rotate: rotate.get_as_degrees(),
        rotate_unit: match rotate {
            Rotation::Degrees(_) => "deg",
            Rotation::Radians(_) => "rad",
            Rotation::Percent(_) => "%",
        }
        .to_string(),
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Patch {
    lengths: [Option<Size>; 4],
    angle: Option<Rotation>,
}

impl Patch {
    fn parse(settings: &[(String, String)]) -> Result<Self, String> {
        let mut patch = Self::default();
        for (name, literal) in settings {
            let (n, unit) = ["px", "%", "deg", "rad"]
                .into_iter()
                .find_map(|unit| Some((literal.strip_suffix(unit)?.parse::<f64>().ok()?, unit)))
                .filter(|(n, _)| n.is_finite())
                .ok_or("Invalid transform literal")?;
            if name == "rotate" {
                patch.angle = Some(match unit {
                    "rad" => Rotation::Radians(n.into()),
                    "deg" => Rotation::Degrees(n.into()),
                    "%" => Rotation::Percent(n.into()),
                    _ => return Err("Expected an angle".into()),
                });
            } else {
                let i = ["x", "y", "width", "height"]
                    .iter()
                    .position(|v| v == name)
                    .ok_or("Unknown transform property")?;
                patch.lengths[i] = Some(match unit {
                    "px" => Size::Pixels(n.into()),
                    "%" => Size::Percent(n.into()),
                    _ => return Err("Expected a length".into()),
                });
            }
        }
        Ok(patch)
    }

    fn read(cp: &CommonProperties) -> Self {
        Self {
            lengths: [cp.x.get(), cp.y.get(), cp.width.get(), cp.height.get()],
            angle: cp.rotate.get(),
        }
    }

    // Only revert a value we still own. A guest binding may have changed
    // during the gesture. Setting a cached value retains its evaluator.
    fn apply(self, cp: &CommonProperties, previous: Self, original: &mut Self) {
        for (i, p) in [&cp.x, &cp.y, &cp.width, &cp.height]
            .into_iter()
            .enumerate()
        {
            if let Some(size) = self.lengths[i] {
                let live = p.get();
                if previous.lengths[i].is_none() || live != previous.lengths[i] {
                    original.lengths[i] = live;
                }
                p.set_if_neq(Some(size));
            } else if previous.lengths[i].is_some() && p.get() == previous.lengths[i] {
                p.set_if_neq(original.lengths[i]);
            }
        }
        if let Some(rotation) = self.angle {
            let live = cp.rotate.get();
            if previous.angle.is_none() || live != previous.angle {
                original.angle = live;
            }
            cp.rotate.set_if_neq(Some(rotation));
        } else if previous.angle.is_some() && cp.rotate.get() == previous.angle {
            cp.rotate.set_if_neq(original.angle);
        }
    }
}

pub(crate) struct PreviewState {
    node: Weak<ExpandedNode>,
    revision: usize,
    original: Patch,
    current: Patch,
}

impl PreviewState {
    pub(crate) fn restore(mut self) {
        if let Some(node) = self.node.upgrade() {
            Patch::default().apply(
                &node.get_common_properties().borrow(),
                self.current,
                &mut self.original,
            );
        }
    }
}

pub(super) fn preview(
    ctx: &RuntimeContext,
    selected: Option<&Rc<ExpandedNode>>,
    revision: usize,
    request: Option<&TransformPreview>,
) -> Result<(), String> {
    let mut active = ctx.design_preview.borrow_mut();
    let selection = selected
        .zip(request)
        .filter(|(node, p)| node.id.to_u32() == p.occurrence && p.revision == revision);
    if active.as_ref().is_some_and(|state| {
        state.revision != revision
            || !selection.is_some_and(|(node, _)| state.node.ptr_eq(&Rc::downgrade(node)))
    }) {
        if let Some(state) = active.take().filter(|s| s.revision == revision) {
            state.restore();
        }
    }
    if request.is_none() {
        return Ok(());
    }
    let (node, p) = selection.ok_or("Selection changed during transform")?;
    let patch = Patch::parse(&p.settings)?;
    let cp = node.get_common_properties();
    let cp = cp.borrow();
    let state = active.get_or_insert_with(|| PreviewState {
        node: Rc::downgrade(node),
        revision,
        original: Patch::read(&cp),
        current: Patch::default(),
    });
    patch.apply(&cp, state.current, &mut state.original);
    state.current = patch;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "3d")]
    #[test]
    fn turning_a_child_over_does_not_reverse_its_layout_frame() {
        let (mut engine, parent, _, child) = crate::spatial::tests::fixture();
        let parent_props = parent.get_common_properties();
        let child_props = child.get_common_properties();
        let p = parent_props.borrow();
        let c = child_props.borrow();
        p.width.set(Some(Size::Pixels(210.into())));
        p.height.set(Some(Size::Pixels(210.into())));
        c.width.set(Some(Size::Percent(100.into())));
        c.height.set(Some(Size::Percent(100.into())));
        c.x.set(Some(Size::Percent(50.into())));
        c.z.set(Some((-88.).into()));
        engine.tick();
        let front = geometry(&engine.runtime_context, &child).unwrap();

        c.rotate_y.set(Some(Rotation::Degrees(180.into())));
        engine.tick();
        let back = geometry(&engine.runtime_context, &child).unwrap();
        assert!(back.quad[0][0] > back.quad[1][0]);
        assert_eq!(back.parent_quad, front.parent_quad);
    }

    #[test]
    fn preview_validates_all_literals_before_writing() {
        assert!(Patch::parse(&[
            ("x".into(), "21%".into()),
            ("rotate".into(), "NaNdeg".into())
        ])
        .is_err());
        assert!(Patch::parse(&[("width".into(), "72rad".into())]).is_err());
        assert!(Patch::parse(&[("id".into(), "1px".into())]).is_err());
        assert_eq!(
            Patch::parse(&[("y".into(), "-12.5px".into())])
                .unwrap()
                .lengths[1]
                .map(parts),
            Some([-12.5, 0.])
        );
    }
    #[test]
    fn changing_drag_constraints_restores_only_previewed_axes() {
        let cp = CommonProperties::default();
        cp.x.set(Some(Size::Percent(15.into())));
        let mut start = Patch::read(&cp);
        let free =
            Patch::parse(&[("x".into(), "16%".into()), ("y".into(), "42px".into())]).unwrap();
        free.apply(&cp, Patch::default(), &mut start);
        let locked = Patch::parse(&[("x".into(), "30%".into())]).unwrap();
        locked.apply(&cp, free, &mut start);
        assert_eq!(cp.y.get(), None);
        Patch::default().apply(&cp, locked, &mut start);
        assert_eq!(Patch::read(&cp), start);
    }

    #[test]
    fn cancellation_keeps_newer_guest_values_and_reactive_bindings() {
        use crate::api::LocalProperty;
        let cp = CommonProperties::default();
        let input = LocalProperty::new(1.0);
        let value = input.clone();
        cp.x.replace_with_computed(
            move || Some(Size::Pixels(value.get().into())),
            &[input.untyped()],
            None,
        );
        let mut start = Patch::read(&cp);
        let movement = Patch::parse(&[("x".into(), "45px".into())]).unwrap();
        movement.apply(&cp, Patch::default(), &mut start);
        assert_eq!(cp.x.get().map(parts), Some([45., 0.]));
        input.set(12.0);
        // The guest may change again before the final mouse-up. Restoring
        // the initial value would lose the update on this second preview.
        cp.rotate.set(Some(Rotation::Degrees(10.into())));
        let next = Patch::parse(&[
            ("x".into(), "60px".into()),
            ("rotate".into(), "24deg".into()),
        ])
        .unwrap();
        next.apply(&cp, movement, &mut start);
        assert_eq!(cp.x.get().map(parts), Some([60., 0.]));
        cp.rotate.set(Some(Rotation::Degrees(15.into())));
        next.apply(&cp, next, &mut start);
        Patch::default().apply(&cp, next, &mut start);
        assert_eq!(cp.rotate.get(), Some(Rotation::Degrees(15.into())));
        assert_eq!(cp.x.get().map(parts), Some([12., 0.]));
    }
}
