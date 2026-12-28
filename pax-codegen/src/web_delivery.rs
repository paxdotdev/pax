//! Resolve loading declarations in the compiler-selected graph. Both Web
//! packaging and the cartridge consume the result of this pass. Never guess
//! active Rust modules, target conditions or import aliases in the CLI.
use color_eyre::eyre::{eyre, Result};
use pax_manifest::{ComponentTemplate, NodeLocation, PaxManifest, PaxType, TemplateNodeId, TypeId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WebDelivery {
    pub application: bool,
    pub sites: usize,
    pub preview: bool,
    pub entries: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub site: Option<usize>,
    pub preview: bool,
}

impl WebDelivery {
    pub fn is_split(&self) -> bool {
        self.application || self.sites > 0
    }

    pub fn from_program(
        program: &PaxManifest,
        roots: &[TypeId],
        loader: Option<&StartupScreens>,
        plan: Option<&crate::split::SplitPlan>,
    ) -> Self {
        let mut delivery = Self {
            application: loader.is_some(),
            sites: plan.map_or(0, |p| p.sites.len()),
            preview: roots.len() == 1
                && loader.is_some_and(|s| s.manifest.main_component_type_id.to_string() == PAX),
            ..Default::default()
        };
        // Only unambiguous literal top-level matches may start a transfer
        // early. Pax resolves all routes, parameters and history as usual.
        let [root] = roots else { return delivery };
        let Some(template) = program.components[root].template.as_ref() else {
            return delivery;
        };
        let routers = top_routers(template);
        let [router] = routers.as_slice() else {
            return delivery;
        };
        let indicator = |parent: &TemplateNodeId| {
            template
                .get_children(parent)
                .into_iter()
                .flatten()
                .filter_map(|id| template.get_node(&id))
                .find(|n| n.type_id.is_loader_declaration())
                .map(|n| {
                    n.type_id.to_string() == PAX && n.settings.iter().flatten().next().is_none()
                })
        };
        // A local outlet next to other root content must not cover the
        // entire document with its indicator, even during a cold visit.
        let full_page = template.get_root().iter().all(|id| {
            id == router
                || matches!(
                    template.get_node(id).unwrap().type_id.get_pax_type(),
                    PaxType::Comment
                )
        });
        let default = indicator(router).unwrap_or(false);
        let branches = &template
            .get_node(router)
            .unwrap()
            .control_flow_settings
            .as_ref()
            .unwrap()
            .route_branches;
        let mut claimed = BTreeSet::new();
        for branch in branches {
            if branch.default {
                continue;
            }
            let Some(path) = &branch.path else { break };
            // A previous pattern may own this literal. Leave the rest to
            // the real matcher instead of compiling a second router in JS.
            if path.contains([':', '*']) {
                break;
            }
            let path = format!(
                "/{}",
                path.split('/')
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("/")
            );
            if !claimed.insert(path.clone()) || !branch.deferred || branch.modal {
                continue;
            }
            let [id] = branch.child_ids.as_slice() else {
                continue;
            };
            delivery.entries.insert(
                path,
                Entry {
                    site: plan.and_then(|p| p.site(root, id)),
                    preview: full_page && indicator(id).unwrap_or(default),
                },
            );
        }
        delivery
    }
}

const PAX: &str = "pax_std::loading_screen::LoaderPax";
fn top_routers(template: &ComponentTemplate) -> Vec<TemplateNodeId> {
    template
        .get_root()
        .into_iter()
        .filter(|id| {
            matches!(
                template.get_node(id).unwrap().type_id.get_pax_type(),
                PaxType::Router
            )
        })
        .collect()
}

fn startup_component(
    template: &ComponentTemplate,
    declaration: &TemplateNodeId,
) -> Result<Option<TypeId>> {
    let children = |id: &TemplateNodeId| {
        template
            .get_children(id)
            .into_iter()
            .flatten()
            .filter(|child| {
                !matches!(
                    template.get_node(child).unwrap().type_id.get_pax_type(),
                    PaxType::Comment
                )
            })
            .collect::<Vec<_>>()
    };
    let marker = template.get_node(declaration).unwrap();
    let mut id = declaration.clone();
    if marker.type_id.is_loader_slot() {
        let nodes = children(declaration);
        match nodes.as_slice() {
            [] => return Ok(None),
            [one] => id = one.clone(),
            _ => {
                return Err(eyre!(
                    "A startup <Loader> needs one self-contained component. Put its artwork in that component's template."
                ))
            }
        }
    }
    let node = template.get_node(&id).unwrap();
    if !children(&id).is_empty()
        || node.settings.iter().flatten().next().is_some()
        || marker.settings.iter().flatten().next().is_some()
        || node.control_flow_settings.is_some()
    {
        return Err(eyre!("Startup loaders run before the application exists. Use a self-contained component, for example <Loader><BootScreen/></Loader>."));
    }
    Ok(Some(node.type_id.clone()))
}

pub struct StartupScreens {
    pub manifest: PaxManifest,
    pub by_entry: BTreeMap<String, String>,
}

// The fallback has no authored call site. Its whole dependency chain must
// remain available if a route fails, even when the startup loader uses it too.
pub(crate) fn application_roots(program: &PaxManifest, roots: &[TypeId]) -> Vec<TypeId> {
    let mut result = roots.to_vec();
    let error = TypeId::build_singleton(TypeId::SPLIT_FAILURE, None);
    if program.components.contains_key(&error)
        && program
            .components
            .values()
            .filter_map(|c| c.template.as_ref())
            .any(|t| t.get_nodes().iter().any(|n| n.splits_subtree()))
    {
        result.push(error);
    }
    result
}

/// Top-level markers are lowered before a cartridge is emitted. Treat the
/// original template as a compiled input on every target.
pub fn declarations(template: &ComponentTemplate) -> Vec<TemplateNodeId> {
    template
        .get_root()
        .into_iter()
        .filter(|id| {
            template
                .get_node(id)
                .unwrap()
                .type_id
                .is_loader_declaration()
        })
        .collect()
}

/// At a routed entry a root indicator is a default on the outlet, never a
/// separate splash. An independent application loader has its own root and
/// therefore cannot capture state from the application it is about to load.
pub fn lower(program: &mut PaxManifest, roots: &[TypeId]) -> Result<Option<StartupScreens>> {
    let mut startup = BTreeMap::new();
    for root in roots {
        let Some(template) = program.components.get_mut(root).unwrap().template.as_mut() else {
            continue;
        };
        let declarations = declarations(template);
        if declarations.is_empty() {
            continue;
        }
        let [id] = declarations.as_slice() else {
            return Err(eyre!("Only one loader is allowed on runnable {root}"));
        };
        let routers = top_routers(template);
        if let [router] = routers.as_slice() {
            let override_present =
                template
                    .get_children(router)
                    .into_iter()
                    .flatten()
                    .any(|child| {
                        template
                            .get_node(&child)
                            .unwrap()
                            .type_id
                            .is_loader_declaration()
                    });
            if override_present {
                template.remove_node(id.clone());
            } else {
                template.move_node(id, NodeLocation::parent(root.clone(), router.clone()));
            }
        } else if routers.is_empty() {
            if let Some(component) = startup_component(template, id)? {
                startup.insert(root.clone(), component);
            }
            template.remove_node(id.clone());
        } else {
            return Err(eyre!("{root} has multiple top-level Routers. Put the loader on each outlet that should use it."));
        }
    }
    // Built-in indicators are also ordinary UI. A standalone <Loader>
    // slot, by contrast, needs an owner that can initiate preparation.
    for (ty, component) in &program.components {
        let Some(template) = component.template.as_ref() else {
            continue;
        };
        if template
            .get_root()
            .iter()
            .any(|id| template.get_node(id).unwrap().type_id.is_loader_slot())
        {
            return Err(eyre!("A top-level <Loader> needs a runnable root. In {ty}, put it inside a Router, Route or Deferred."));
        }
    }
    let screens: Vec<_> = startup.values().cloned().collect();
    let Some(root) = screens.first() else {
        return Ok(None);
    };
    for screen in &screens {
        let Some(component) = program.components.get(screen) else {
            return Err(eyre!(
                "Expected a self-contained component in the startup <Loader>"
            ));
        };
        if component.is_primitive || component.template.is_none() || roots.contains(screen) {
            return Err(eyre!(
                "Startup loader {screen} must be a separate Pax component with a template"
            ));
        }
    }
    let mut loader = program.clone();
    loader.main_component_type_id = root.clone();
    for c in loader.components.values_mut() {
        c.is_main_component = c.type_id == *root;
    }
    let keep = reachable(program, &application_roots(program, roots));
    let indicator = reachable(program, &screens);
    if roots.iter().any(|root| indicator.contains(root)) {
        return Err(eyre!(
            "A startup loader cannot contain the application it is loading"
        ));
    }
    let only_loader: BTreeSet<_> = indicator.difference(&keep).cloned().collect();
    program.components.retain(|id, _| !only_loader.contains(id));
    program.type_table.retain(|id, _| !only_loader.contains(id));
    let unused: BTreeSet<_> = loader
        .components
        .iter()
        .filter(|(id, c)| !c.is_struct_only_component && !indicator.contains(*id))
        .map(|(id, _)| id.clone())
        .collect();
    loader.components.retain(|id, _| !unused.contains(id));
    loader.type_table.retain(|id, _| !unused.contains(id));
    if loader
        .components
        .values()
        .filter_map(|c| c.template.as_ref())
        .flat_map(|t| t.get_nodes())
        .any(|n| n.splits_subtree())
    {
        return Err(eyre!(
            "An application loading screen cannot itself require split content"
        ));
    }
    Ok(Some(StartupScreens {
        manifest: loader,
        by_entry: startup
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }))
}

fn reachable(program: &PaxManifest, roots: &[TypeId]) -> BTreeSet<TypeId> {
    let mut found = BTreeSet::new();
    let mut stack = roots.to_vec();
    while let Some(id) = stack.pop() {
        let Some(component) = program.components.get(&id) else {
            continue;
        };
        if !found.insert(id) {
            continue;
        }
        if let Some(template) = &component.template {
            stack.extend(template.get_nodes().iter().map(|n| n.type_id.clone()));
        }
    }
    found
}

#[cfg(test)]
#[path = "web_delivery_tests.rs"]
mod tests;
