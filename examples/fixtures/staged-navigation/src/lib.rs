use pax_kit::*;

pax_kit::runnable! { root: crate::StagedNavigation }

#[pax]
#[file("lib.pax")]
pub struct StagedNavigation {}

#[pax]
#[file("section.pax")]
pub struct NavigationSection {
    pub heading: Property<String>,
    pub instruction: Property<String>,
    pub action: Property<String>,
    pub delivery: Property<bool>,
}
