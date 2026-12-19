//! Inspection of one live occurrence in an authored component scope.
use crate::api::{math::Point2, Window};
use crate::{
    ExpandedNode, ExpandedNodeIdentifier, PaxEngine, RuntimeContext, RuntimeSettingsSource,
};
use kurbo::{BezPath, Line, ParamCurve, ParamCurveNearest, Rect, Shape};
use pax_manifest::{PaxManifest, SettingElement, TypeId, ValueDefinition};
use pax_message::scene::{Outline, SceneNode, SceneProperty, SceneQuery, SceneSnapshot};
use std::rc::Rc;
mod transform;
pub(crate) use transform::PreviewState;

fn label(id: &TypeId) -> String {
    id.get_pascal_identifier().unwrap_or_else(|| id.to_string())
}

fn identity(node: &ExpandedNode, manifest: &PaxManifest) -> SceneNode {
    let instance = node.instance_node.borrow();
    let base = instance.base();
    let id = base.template_node_identifier.as_ref();
    let template = id.and_then(|id| manifest.get_template_node(id));
    let ty = template
        .map(|n| &n.type_id)
        .unwrap_or(&manifest.main_component_type_id);
    let owner = id
        .map(|id| id.get_containing_component_type_id())
        .filter(|id| manifest.components.contains_key(id))
        .unwrap_or_else(|| manifest.main_component_type_id.clone());
    let source = manifest
        .components
        .get(&owner)
        .and_then(|c| c.template.as_ref())
        .and_then(|t| t.get_file_path());
    SceneNode {
        occurrence: node.id.to_u32(),
        name: label(ty),
        component: ty.to_string(),
        user_id: node.get_common_properties().borrow().id.get(),
        owner: owner.to_string(),
        template_node: template
            .and_then(|_| id)
            .map(|id| id.get_template_node_id().as_usize()),
        source,
        source_line: template
            .and_then(|t| t.selector_info.source_location.as_ref())
            .map(|p| p.start_line_col.0 + 1),
        can_enter: manifest
            .components
            .get(ty)
            .is_some_and(|c| !c.is_primitive && c.template.is_some()),
    }
}

// Slotted children can have different render and template parents. Only their
// declaring component (and that exact occurrence of it) owns an inline setting.
fn in_scope(
    mut node: Rc<ExpandedNode>,
    scope: &ExpandedNode,
    manifest: &PaxManifest,
) -> Option<Rc<ExpandedNode>> {
    loop {
        let owner = node.containing_component.upgrade()?;
        if owner.id == scope.id {
            let instance = node.instance_node.borrow();
            let id = instance.base().template_node_identifier.as_ref()?;
            let def = manifest.get_template_node(id)?;
            return (def.control_flow_settings.is_none() && def.raw_comment_string.is_none())
                .then(|| node.clone());
        }
        node = owner;
    }
}

fn effects(
    selected: &Rc<ExpandedNode>,
    scope: &ExpandedNode,
    manifest: &PaxManifest,
    declared: &[String],
) -> Vec<Rc<ExpandedNode>> {
    let mut result = Vec::new();
    let mut parent = selected.render_parent.borrow().upgrade();
    while let Some(node) = parent {
        if node.id == scope.id {
            break;
        }
        #[cfg(feature = "shaders")]
        let shader = node.shader_effect_bound.get();
        #[cfg(not(feature = "shaders"))]
        let shader = false;
        if shader || !declared.is_empty() {
            if let Some(wrapper) = in_scope(node.clone(), scope, manifest) {
                if wrapper.id != selected.id
                    && !result.iter().any(|n: &Rc<ExpandedNode>| n.id == wrapper.id)
                    && (shader || declared.contains(&identity(&wrapper, manifest).name))
                {
                    result.push(wrapper);
                }
            }
        }
        parent = node.render_parent.borrow().upgrade();
    }
    result
}

fn property_rgba(
    value: Option<&crate::api::PaxValue>,
    inline: Option<&ValueDefinition>,
) -> Option<[u8; 4]> {
    use crate::api::PaxValue;
    let color = match (value, inline) {
        (Some(PaxValue::Color(color)), _) => color,
        // A shape coerces fill=RED into a stack. Only expose the shorthand
        // literal, never a color sampled from a list, gradient or expression.
        (
            Some(PaxValue::Vec(layers)),
            Some(ValueDefinition::LiteralValue(PaxValue::Color(color))),
        ) if layers.len() == 1 => color,
        _ => return None,
    };
    Some(color.to_rgba_0_1().map(|v| (v * 255.).round() as u8))
}

fn properties(node: &ExpandedNode, manifest: &PaxManifest) -> Vec<SceneProperty> {
    let instance = node.instance_node.borrow();
    let Some(template) = instance
        .base()
        .template_node_identifier
        .as_ref()
        .and_then(|id| manifest.get_template_node(id))
    else {
        return vec![];
    };
    let scope = node.properties_scope.borrow();
    let resolved = node.resolved_property_provenance.borrow();
    let inline = template.settings.as_deref().unwrap_or_default();
    let defaults = manifest
        .components
        .get(&template.type_id)
        .map(|c| &c.defaults);
    let mut properties = manifest.get_all_component_property_definitions(&template.type_id);
    // Public component controls first, then common placement and style properties.
    let custom = manifest.type_table.get(&template.type_id);
    properties.sort_by_key(|p| {
        !custom.is_some_and(|t| t.property_definitions.iter().any(|def| def.name == p.name))
    });
    let mut seen = std::collections::HashSet::new();
    properties
        .into_iter()
        .filter(|p| !p.name.starts_with('_') && seen.insert(p.name.clone()))
        .map(|p| {
            let entry = resolved.get(&p.name);
            let inline_value = inline.iter().rev().find_map(|s| match s {
                SettingElement::Setting(key, value) if key.token_value == p.name => Some(value),
                _ => None,
            });
            // Component defaults are installed in the callee's scope, outside
            // the caller's resolved settings columns.
            let inherited = defaults.and_then(|rows| rows.iter().find(|d| d.name == p.name));
            let definition = inline_value
                .or_else(|| entry.map(|e| &e.value))
                .or_else(|| inherited.map(|d| &d.value));
            let origin = if inline_value.is_some() {
                "Instance".to_owned()
            } else if let Some(e) = entry {
                let mut origin = match &e.source {
                    RuntimeSettingsSource::ComponentDefault => "Component default".into(),
                    RuntimeSettingsSource::ComponentSettings => "@settings".into(),
                    RuntimeSettingsSource::ImportedLayer {
                        provider_type_id, ..
                    } => label(provider_type_id),
                    RuntimeSettingsSource::Inline => "Instance".into(),
                };
                if let Some(selector) = &e.selector {
                    use pax_manifest::SelectorExpr::*;
                    origin.push(' ');
                    origin.push_str(&match selector {
                        Type(s) => s.clone(),
                        Class(s) => format!(".{s}"),
                        Id(s) => format!("#{s}"),
                    });
                }
                if e.condition.is_some() {
                    origin.push_str(" · conditional");
                }
                origin
            } else if inherited.is_some() {
                "Component default".into()
            } else {
                "Default".into()
            };
            let (authored, formula) = match definition {
                Some(ValueDefinition::Expression(e)) => (Some(format!("={}", e.expression)), true),
                Some(ValueDefinition::Identifier(e)) if p.name != "id" => {
                    (Some(format!("={}", e.name)), true)
                }
                Some(ValueDefinition::DoubleBinding(e)) => (Some(format!("bind:{}", e.name)), true),
                Some(v) => (Some(v.to_string()), false),
                None => (None, false),
            };
            let value = scope.get(&p.name).and_then(|v| match v.get_as_pax_value() {
                crate::api::PaxValue::Option(inner) => *inner,
                value => Some(value),
            });
            let rgba = property_rgba(value.as_ref(), inline_value);
            SceneProperty {
                value: value.map(|v| v.to_string()),
                rgba,
                authored,
                origin,
                formula,
                type_name: label(&p.type_id),
                name: p.name,
            }
        })
        .collect()
}

// Clip the four real outline edges. Stroking an intersected bounding box would
// invent new selection edges across the middle of a partially occluded control.
fn visible_segments(line: Line, clips: &[BezPath], result: &mut Outline) {
    let mut ts = vec![0., 1.];
    for clip in clips {
        for segment in clip.segments() {
            ts.extend(
                segment
                    .intersect_line(line)
                    .into_iter()
                    .map(|i| i.line_t.clamp(0., 1.)),
            );
        }
    }
    ts.sort_by(f64::total_cmp);
    for interval in ts.windows(2) {
        let (a, b) = (interval[0], interval[1]);
        if b - a < 1.0e-8 {
            continue;
        }
        let mid = line.eval((a + b) * 0.5);
        // Include strokes coincident with the clip boundary.
        if clips.iter().all(|clip| {
            clip.contains(mid)
                || clip
                    .segments()
                    .any(|s| s.nearest(mid, 0.05).distance_sq < 1.0e-6)
        }) {
            let (p, q) = (line.eval(a), line.eval(b));
            result.push([[p.x, p.y], [q.x, q.y]]);
        }
    }
}

fn outline(ctx: &RuntimeContext, node: &Rc<ExpandedNode>) -> Outline {
    let Some(plane) = ctx.presented_projection_for_node(node) else {
        return vec![];
    };
    let (w, h) = node.transform_and_bounds.get().bounds;
    let corners = plane.footprint(Rect::new(0., 0., w, h), None);
    let mut clips = Vec::new();
    let mut child = node.clone();
    while !child.is_unclippable() {
        let parent = child.render_parent.borrow().upgrade();
        let Some(parent) = parent else { break };
        if let Some(clip) = ctx.presented_clip_path(&parent) {
            clips.push(clip);
        }
        child = parent;
    }
    let mut result = Vec::new();
    for (a, b) in corners.iter().zip(corners.iter().cycle().skip(1)) {
        visible_segments(Line::new(*a, *b), &clips, &mut result);
    }
    result
}

pub fn inspect_scene(
    engine: &PaxEngine,
    manifest: &PaxManifest,
    revision: usize,
    query: &SceneQuery,
) -> Result<SceneSnapshot, String> {
    let ctx = &engine.runtime_context;
    let _graph = ctx.property_graph.enter();
    let root = ctx
        .get_userland_root_expanded_node()
        .or_else(|| ctx.get_root_expanded_node())
        .ok_or("The project is still mounting")?;
    let by_id = |id| {
        ctx.get_expanded_node_by_eid(ExpandedNodeIdentifier(id))
            .filter(|n| n.attached.get() > 0)
    };
    let same = |n: &Rc<ExpandedNode>, anchor: &SceneNode| {
        let current = identity(n, manifest);
        current.owner == anchor.owner
            && current.name == anchor.name
            && match &anchor.user_id {
                Some(id) => current.user_id.as_ref() == Some(id),
                None => current.template_node == anchor.template_node,
            }
    };
    let recover = |anchor: &SceneNode, parent: &ExpandedNode| {
        let candidates = if let Some(id) = &anchor.user_id {
            ctx.get_expanded_nodes_by_id(id)
        } else {
            let owner = manifest
                .components
                .keys()
                .find(|id| id.to_string() == anchor.owner)?;
            let node = pax_manifest::TemplateNodeId::build(anchor.template_node?);
            ctx.get_expanded_nodes_by_global_ids(
                &pax_manifest::UniqueTemplateNodeIdentifier::build(owner.clone(), node),
            )
        };
        let mut matches = candidates.into_iter().filter(|n| {
            n.attached.get() > 0
                && same(n, anchor)
                && in_scope(n.clone(), parent, manifest).is_some_and(|found| found.id == n.id)
        });
        let found = matches.next()?;
        matches.next().is_none().then_some(found)
    };
    let scope = if query.scope_path.is_empty() {
        query
            .scope
            .and_then(by_id)
            .filter(|n| {
                identity(n, manifest).can_enter
                    && query.scope_anchor.as_ref().is_none_or(|a| same(n, a))
            })
            .unwrap_or_else(|| root.clone())
    } else {
        let mut current = root.clone();
        for anchor in &query.scope_path {
            let child = by_id(anchor.occurrence)
                .filter(|n| {
                    same(n, anchor)
                        && in_scope(n.clone(), &current, manifest)
                            .is_some_and(|found| found.id == n.id)
                })
                .or_else(|| recover(anchor, &current));
            let Some(child) = child.filter(|n| identity(n, manifest).can_enter) else {
                break;
            };
            current = child;
        }
        current
    };
    if query.present_scope
        || (!query.scope_path.is_empty() && query.scope != Some(scope.id.to_u32()))
    {
        set_scope(ctx, &root, &scope);
    }
    let selected = query
        .selected
        .and_then(by_id)
        .and_then(|n| in_scope(n, &scope, manifest))
        .filter(|n| query.selected_anchor.as_ref().is_none_or(|a| same(n, a)))
        .or_else(|| recover(query.selected_anchor.as_ref()?, &scope));
    transform::preview(
        ctx,
        selected.as_ref(),
        revision,
        query.transform_preview.as_ref(),
    )?;
    let hit = query.point.and_then(|[x, y]| {
        ctx.get_elements_beneath_ray(
            Some(scope.clone()),
            Point2::<Window>::new(x, y),
            false,
            vec![],
            false,
        )
        .into_iter()
        .find_map(|n| {
            let target = in_scope(n.clone(), &scope, manifest)?;
            if let Some(mut delta) = query
                .scroll_delta
                .filter(|d| d.iter().all(|v| v.is_finite()))
            {
                let mut ancestor = Some(n);
                while let Some(current) = ancestor {
                    delta = current
                        .instance_node
                        .borrow()
                        .scroll_design_viewport(&current, ctx, delta);
                    if delta.iter().all(|v| v.abs() < 0.001) {
                        break;
                    }
                    ancestor = current.render_parent.borrow().upgrade();
                }
            }
            Some(target)
        })
    });
    let wrappers = selected
        .as_ref()
        .map(|n| effects(n, &scope, manifest, &query.effect_types))
        .unwrap_or_default();
    let inspected = wrappers
        .iter()
        .find(|n| {
            Some(n.id.to_u32()) == query.effect
                && query.effect_anchor.as_ref().is_none_or(|a| same(n, a))
        })
        .or_else(|| {
            let anchor = query.effect_anchor.as_ref()?;
            let mut matches = wrappers.iter().filter(|n| same(n, anchor));
            let found = matches.next()?;
            matches.next().is_none().then_some(found)
        })
        .or(selected.as_ref());
    if let Some(preview) = &query.preview {
        let node = inspected
            .filter(|n| n.id.to_u32() == preview.occurrence && preview.revision == revision)
            .ok_or("The inspected occurrence has changed")?;
        preview_number(node, manifest, &preview.property, preview.value)?;
    }
    Ok(SceneSnapshot {
        revision,
        hierarchy: (query.hierarchy || query.include_geometry)
            .then(|| transform::hierarchy(ctx, &scope, manifest, query.include_geometry)),
        geometry: selected.as_ref().and_then(|n| transform::geometry(ctx, n)),
        source_stamp: None,
        scope: identity(&scope, manifest),
        properties: if query.properties {
            inspected
                .map(|n| properties(n, manifest))
                .unwrap_or_default()
        } else {
            vec![]
        },
        inspected: inspected.map(|n| identity(n, manifest)),
        hover_outline: hit.as_ref().map(|n| outline(ctx, n)).unwrap_or_default(),
        selection_outline: selected
            .as_ref()
            .map(|n| outline(ctx, n))
            .unwrap_or_default(),
        hit: hit.map(|n| identity(&n, manifest)),
        selected: selected.map(|n| identity(&n, manifest)),
        effects: wrappers.iter().map(|n| identity(n, manifest)).collect(),
    })
}

fn preview_number(
    node: &ExpandedNode,
    manifest: &PaxManifest,
    name: &str,
    value: f64,
) -> Result<(), String> {
    use crate::api::{Numeric, PaxValue};
    let instance = node.instance_node.borrow();
    let template = instance
        .base()
        .template_node_identifier
        .as_ref()
        .and_then(|id| manifest.get_template_node(id));
    let literal = template.and_then(|t| t.settings.as_ref()).is_some_and(|settings| settings.iter().any(|s|
        matches!(s, SettingElement::Setting(k, ValueDefinition::LiteralValue(PaxValue::Numeric(_))) if k.token_value == name)));
    if !literal || !value.is_finite() {
        return Err("Live dragging requires an inline numeric literal.".into());
    }
    let variables = node.properties_scope.borrow();
    let prop = variables.get(name).ok_or("Property unavailable")?;
    if let Some(number) = prop.typed_property::<f64>() {
        number.set(value);
    } else if let Some(number) = prop.typed_property::<Numeric>() {
        number.set(value.into());
    } else {
        return Err("This numeric type supports explicit value entry.".into());
    }
    Ok(())
}

fn set_scope(ctx: &RuntimeContext, root: &Rc<ExpandedNode>, scope: &Rc<ExpandedNode>) {
    let target = (scope.id != root.id).then_some(scope.id.to_u32());
    let mut path = Vec::new();
    if target.is_some() {
        let mut node = Some(scope.clone());
        while let Some(current) = node {
            path.push(current.id.to_u32());
            node = current.presentation_parent_node();
        }
        path.reverse();
    }
    if *ctx.design_scope_path.borrow() == path {
        return;
    }
    let previous = ctx.design_scope_path.replace(path.clone());
    // Rebind only the roots of siblings whose visibility changed. Ordinary Play
    // sessions incur no extra reactive properties or per-frame scene traversal.
    let parents: std::collections::BTreeSet<_> = previous.iter().chain(&path).copied().collect();
    for id in parents {
        if let Some(parent) = ctx.get_expanded_node_by_eid(ExpandedNodeIdentifier(id)) {
            for child in parent.mounted_children.borrow().iter() {
                let child_id = child.id.to_u32();
                if hidden_branch(&previous, id, child_id) != hidden_branch(&path, id, child_id) {
                    child.bind_presentation_opacity(ctx);
                }
            }
        }
    }
}

pub(crate) fn hidden_branch(path: &[u32], parent: u32, child: u32) -> bool {
    path.windows(2)
        .any(|pair| pair[0] == parent && pair[1] != child)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_shorthand_survives_coercion_without_flattening_authored_stacks() {
        use crate::api::{CoercionRules, Fill, ToPaxValue};
        let literal = pax_manifest::utils::parse_value("rgba(17, 44, 88, 128)")
            .unwrap()
            .unwrap();
        let ValueDefinition::LiteralValue(color) = &literal else {
            panic!("expected a color literal")
        };
        let fills = Vec::<Fill>::try_coerce(color.clone()).unwrap();
        let stack = fills.clone().to_pax_value();
        let expected = Some([17, 44, 88, 128]);
        assert_eq!(property_rgba(Some(color), None), expected);
        assert_eq!(property_rgba(Some(&stack), Some(&literal)), expected);
        let layers = [fills.clone(), fills].concat().to_pax_value();
        assert_eq!(property_rgba(Some(&layers), Some(&literal)), None);
        let list = ValueDefinition::List(vec![literal]);
        assert_eq!(property_rgba(Some(&stack), Some(&list)), None);
        assert_eq!(property_rgba(Some(&stack), None), None);
    }

    #[test]
    fn clips_real_outline_edges_through_nested_scroll_frames() {
        let clips = [
            Rect::new(4., 0., 14., 12.).to_path(0.1),
            Rect::new(0., 0., 10., 7.).to_path(0.1),
        ];
        let mut visible = Vec::new();
        visible_segments(Line::new((0., 0.), (20., 10.)), &clips, &mut visible);
        assert_eq!(visible, vec![[[4., 2.], [10., 5.]]]);
        visible.clear();
        visible_segments(Line::new((0., 9.), (20., 9.)), &clips, &mut visible);
        assert!(visible.is_empty());
    }

    #[test]
    fn isolation_keeps_the_exact_occurrence_and_its_entire_subtree() {
        let path = [1, 3, 7];
        assert!(hidden_branch(&path, 3, 6));
        assert!(hidden_branch(&path, 1, 2));
        assert!(!hidden_branch(&path, 3, 7));
        assert!(!hidden_branch(&path, 7, 8));
        assert!(!hidden_branch(&[], 3, 6));
    }
}
