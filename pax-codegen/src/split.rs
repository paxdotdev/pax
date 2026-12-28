//! Partition a resolved program at authored projection boundaries. Component
//! identity comes from source analysis, including aliases, slots and dependencies.
//! The Wasm linker handles Rust calls, data and generics beyond this graph.

use pax_manifest::cartridge_generation::ComponentInfo;
use pax_manifest::{ComponentTemplate, PaxManifest, PaxType, TemplateNodeId, TypeId};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Site = (TypeId, usize);

/// An empty membership set means the definition belongs to the entry module.
/// Exact membership allows two pages to share an implementation without
/// introducing an edge from the entry module or an unrelated page.
#[derive(Default, Debug)]
pub struct SplitPlan {
    pub sites: Vec<Vec<Site>>,
    pub groups: BTreeMap<BTreeSet<usize>, BTreeSet<TypeId>>,
}

impl SplitPlan {
    pub fn analyze(program: &PaxManifest, roots: &[TypeId]) -> Self {
        let mut sites = BTreeMap::new();
        let mut queue: VecDeque<_> = crate::web_delivery::application_roots(program, roots)
            .into_iter()
            .map(|id| (id, None))
            .collect();
        let mut visited: BTreeMap<TypeId, BTreeSet<Option<usize>>> = BTreeMap::new();
        while let Some((ty, owner)) = queue.pop_front() {
            let Some(c) = program.components.get(&ty) else {
                continue;
            };
            if !visited.entry(ty.clone()).or_default().insert(owner) {
                continue;
            }
            let Some(template) = &c.template else {
                continue;
            };
            visit_children(&ty, template, &mut sites, &mut queue, owner);
        }
        // A body made entirely from types that are also eager needs no
        // transfer. Keep its normal Deferred scheduling, but avoid emitting
        // an empty linker point or a synthetic network request.
        let mut exclusive = vec![Vec::new(); sites.len()];
        for (ty, owners) in &visited {
            if !owners.contains(&None) {
                for &index in owners.iter().flatten() {
                    exclusive[index].push(ty);
                }
            }
        }
        // Distinct invocations (including their own bindings and loader)
        // can need exactly the same code. Emit one linker point in that case.
        // Otherwise the linker can fold both functions into a shared module
        // and leave the two entry points without any files of their own.
        let mut plan = Self::default();
        let mut unique = BTreeMap::new();
        let mut indices = vec![0; sites.len()];
        let mut ordered: Vec<_> = sites.into_iter().collect();
        ordered.sort_by_key(|(_, index)| *index);
        for (site, old) in ordered {
            let needed = std::mem::take(&mut exclusive[old]);
            if needed.is_empty() {
                continue;
            }
            let index = *unique.entry(needed).or_insert_with(|| {
                plan.sites.push(Vec::new());
                plan.sites.len() - 1
            });
            plan.sites[index].push(site);
            indices[old] = index;
        }
        for ty in program.components.keys() {
            let owners = visited.remove(ty).unwrap_or_default();
            let group = if owners.contains(&None) {
                BTreeSet::new()
            } else {
                owners
                    .into_iter()
                    .flatten()
                    .map(|old| indices[old])
                    .collect()
            };
            plan.groups.entry(group).or_default().insert(ty.clone());
        }
        plan
    }

    pub fn site(&self, component: &TypeId, node: &TemplateNodeId) -> Option<usize> {
        self.sites.iter().position(|sites| {
            sites
                .iter()
                .any(|(ty, id)| ty == component && *id == node.as_usize())
        })
    }
}

fn visit_children(
    containing: &TypeId,
    template: &ComponentTemplate,
    sites: &mut BTreeMap<Site, usize>,
    queue: &mut VecDeque<(TypeId, Option<usize>)>,
    owner: Option<usize>,
) {
    let mut stack: Vec<_> = template
        .get_root()
        .into_iter()
        .rev()
        .map(|id| (id, owner))
        .collect();
    while let Some((id, owner)) = stack.pop() {
        let node = template.get_node(&id).expect("resolved template child");
        queue.push_back((node.type_id.clone(), owner));
        let Some(children) = template.get_children(&id) else {
            continue;
        };
        let split = node.splits_subtree();
        for child in children.into_iter().rev() {
            let ty = &template.get_node(&child).unwrap().type_id;
            if matches!(ty.get_pax_type(), PaxType::Comment) {
                continue;
            }
            // The indicator must be available before its content, even when
            // it reads properties or the incoming route in the caller's scope.
            let next = if split && !ty.is_loader_declaration() {
                let index = sites.len();
                Some(
                    *sites
                        .entry((containing.clone(), id.as_usize()))
                        .or_insert(index),
                )
            } else {
                owner
            };
            stack.push((child, next));
        }
    }
}

#[derive(Serialize)]
pub struct Delivery {
    pub entry: Vec<Descriptor>,
    pub fragments: Vec<Fragment>,
    pub sites: Vec<SiteCode>,
}

#[derive(Serialize)]
pub struct Descriptor {
    component: String,
    symbol: String,
}

#[derive(Serialize)]
pub struct Fragment {
    id: usize,
    literal: String,
    registry: Vec<Descriptor>,
}

#[derive(Serialize)]
pub struct SiteCode {
    index: usize,
    origins: Vec<Origin>,
    fragments: Vec<usize>,
}

#[derive(Serialize)]
struct Origin {
    component: String,
    node: usize,
}

impl SplitPlan {
    /// The same descriptor factory and binary encoding serve the entry and
    /// every fragment. Only the entry table is reachable at program startup.
    pub(crate) fn partition(
        &self,
        runtime: &mut PaxManifest,
        descriptors: &[ComponentInfo],
    ) -> Delivery {
        let mut code = Delivery {
            entry: Vec::new(),
            fragments: Vec::new(),
            sites: self
                .sites
                .iter()
                .enumerate()
                .map(|(index, origins)| SiteCode {
                    index,
                    origins: origins
                        .iter()
                        .map(|(ty, node)| Origin {
                            component: ty.to_string(),
                            node: *node,
                        })
                        .collect(),
                    fragments: vec![],
                })
                .collect(),
        };
        for (members, types) in &self.groups {
            let registry = descriptors
                .iter()
                .filter(|c| types.contains(&c.type_id))
                .map(|c| Descriptor {
                    component: c.type_id.to_string(),
                    symbol: c.symbol_identifier.clone(),
                })
                .collect();
            if members.is_empty() {
                code.entry = registry;
                continue;
            }
            let id = code.fragments.len();
            for index in members {
                code.sites[*index].fragments.push(id);
            }
            let mut part = PaxManifest {
                main_component_type_id: runtime.main_component_type_id.clone(),
                components: BTreeMap::new(),
                type_table: Default::default(),
                assets_dirs: Vec::new(),
                engine_import_path: runtime.engine_import_path.clone(),
            };
            for ty in types {
                part.components
                    .insert(ty.clone(), runtime.components.remove(ty).unwrap());
                if let Some(definition) = runtime.type_table.remove(ty) {
                    part.type_table.insert(ty.clone(), definition);
                }
            }
            let bytes =
                pax_manifest::binary::to_release_vec(&part).expect("encode release fragment");
            code.fragments.push(Fragment {
                id,
                literal: proc_macro2::Literal::byte_string(&bytes).to_string(),
                registry,
            });
        }
        code
    }
}
