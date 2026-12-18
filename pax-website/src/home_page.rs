#![allow(unused_imports)]

use crate::{example_sources::sources, MobileSourceSheet, PortalSection, SiteTheme};
use pax_kit::*;

#[pax]
#[file("source_sheet.pax")]
pub struct SourceSheet {
    pub title: Property<String>,
    pub sources: Property<Vec<ExampleSource>>,
    pub selected_source: Property<usize>,
    pub light_mode: Property<bool>,
    pub mounted_count: Property<usize>,
    pub open: Property<bool>,
    pub compact: Property<bool>,
    pub drawer_open: Property<bool>,
}

#[pax]
#[file("home_page.pax")]
pub struct HomePage {
    pub light_mode: Property<bool>,
    pub scroll_y: Property<f64>,
    pub hero_span: Property<f64>,
    pub authoring_span: Property<f64>,
    pub runtime_span: Property<f64>,
    pub gallery_offset: Property<f64>,
    pub hero_source_open: Property<bool>,
    pub hero_source_expanded: Property<bool>,
    pub source_overlay_open: Property<bool>,
    pub source_sheets_mounted: Property<usize>,
    pub compact_sources: Property<bool>,
    pub hero_source_selected: Property<usize>,
    // All source presentations explicitly share this page-scoped preference.
    pub runtime_source_open: Property<bool>,
    pub runtime_source_expanded: Property<bool>,
    pub runtime_source_selected: Property<usize>,
    pub authoring_source_open: Property<bool>,
    pub authoring_source_selected: Property<usize>,
    pub authoring_height: Property<f64>,
    pub authoring_sources: Property<Vec<ExampleSource>>,
    pub steerable_source_open: Property<bool>,
    pub steerable_source_expanded: Property<bool>,
    pub steerable_source_selected: Property<usize>,
    pub gallery_source_open: Property<bool>,
    pub gallery_source_expanded: Property<bool>,
    pub gallery_source_selected: Property<usize>,
    pub open_source_source_open: Property<bool>,
    pub open_source_source_expanded: Property<bool>,
    pub open_source_source_selected: Property<usize>,
    pub resource_source_open: Property<bool>,
    pub resource_source_expanded: Property<bool>,
    pub resource_source_selected: Property<usize>,
    pub hero_height: Property<f64>,
    pub updates_open: Property<bool>,
    pub steerable_height: Property<f64>,
    pub portal_stack_height: Property<f64>,
    pub runtime_height: Property<f64>,
    pub gallery_height: Property<f64>,
    pub open_source_height: Property<f64>,
    pub resource_height: Property<f64>,
    pub hero_sources: Property<Vec<ExampleSource>>,
    pub steerable_sources: Property<Vec<ExampleSource>>,
    pub runtime_sources: Property<Vec<ExampleSource>>,
    pub feature_gallery_sources: Property<Vec<ExampleSource>>,
    pub open_source_sources: Property<Vec<ExampleSource>>,
    pub resource_sources: Property<Vec<ExampleSource>>,
}

impl HomePage {
    pub fn notify(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.updates_open.set(true);
    }

    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        ctx.declare_row_height("authoring_row", crate::authoring_section::HEIGHT_SOURCE)
            .expect("authoring row measures its content stack");
        ctx.declare_projected_height("runtime_row", crate::runtime_section::HEIGHT_SOURCE)
            .expect("device row projects the runtime content stack");
        ctx.declare_projected_height("gallery_row", crate::feature_gallery::HEIGHT_SOURCE)
            .expect("gallery row projects the carousel content stack");
        let viewport = ctx.bounds_self.clone();
        let scroll = self.scroll_y.local();
        let hero = self.hero_height.local();
        let runtime = self.runtime_height.local();
        let authoring = self.authoring_height.local();
        let deps = [
            viewport.untyped(),
            scroll.untyped(),
            hero.untyped(),
            runtime.untyped(),
            authoring.untyped(),
        ];
        let hero_span = self.hero_span.local();
        let authoring_span = self.authoring_span.local();
        let runtime_span = self.runtime_span.local();
        let gallery_offset = self.gallery_offset.local();
        let update_story = move || {
            let story = crate::scroll_story::OpeningStory::sample(
                scroll.get(),
                viewport.get(),
                hero.get(),
                authoring.get(),
                runtime.get(),
            );
            hero_span.set_if_neq(story.hero_span);
            authoring_span.set_if_neq(story.authoring_span);
            runtime_span.set_if_neq(story.runtime_span);
            gallery_offset.set_if_neq(story.gallery_offset);
        };
        update_story();
        ctx.subscribe(&deps, update_story);
        for (open, section) in [
            (&self.hero_source_open, "hero"),
            (&self.runtime_source_open, "devices"),
            (&self.authoring_source_open, "cube"),
            (&self.steerable_source_open, "steerable"),
            (&self.gallery_source_open, "toolkit"),
            (&self.open_source_source_open, "open_source"),
            (&self.resource_source_open, "footer"),
        ] {
            crate::analytics::watch_drawer(ctx, open, section);
        }
        let bounds = ctx.bounds_self.clone();
        let compact = self.compact_sources.local();
        let overlay_open = self.source_overlay_open.local();
        let mounted = self.source_sheets_mounted.local();
        let cube = self.authoring_source_open.local();
        let drawers = [
            (&self.hero_source_open, &self.hero_source_expanded),
            (&self.runtime_source_open, &self.runtime_source_expanded),
            (&self.steerable_source_open, &self.steerable_source_expanded),
            (&self.gallery_source_open, &self.gallery_source_expanded),
            (
                &self.open_source_source_open,
                &self.open_source_source_expanded,
            ),
            (&self.resource_source_open, &self.resource_source_expanded),
        ]
        .map(|(open, expanded)| (open.local(), expanded.local()));
        let mut deps = vec![bounds.untyped(), mounted.untyped(), cube.untyped()];
        for (open, expanded) in &drawers {
            deps.extend([open.untyped(), expanded.untyped()]);
        }
        let update = move || {
            let is_compact = bounds.get().0 < 600.0;
            if compact.set_if_neq(is_compact) && is_compact {
                // The drawer itself now fills the screen. A later resize back
                // to desktop must not reopen a previously expanded sheet.
                for (_, expanded) in &drawers {
                    expanded.set_if_neq(false);
                }
            }
            overlay_open.set_if_neq(
                mounted.get() > 0
                    || cube.get()
                    || drawers
                        .iter()
                        .any(|(open, expanded)| expanded.get() || (is_compact && open.get())),
            );
        };
        update();
        ctx.subscribe(&deps, update);
        let mut hero = sources!(
            "",
            "hero_section.pax",
            "hero_section.rs",
            "rotating_headline.pax",
            "hero_letter.pax",
            "hero_letter.rs",
            "site_logo.pax",
        );
        hero.extend(sources!(
            "../../pax-std/src/drawing/pax_logo/",
            "animated_pax_logo.pax",
        ));
        self.hero_sources.set(hero);
        self.authoring_sources.set(sources!(
            "../../examples/increment-cube/src/",
            "increment.pax",
            "lib.rs",
            "room.pax",
        ));
        self.runtime_sources.set(sources!(
            "",
            "device_carousel.pax",
            "device_carousel.rs",
            "showcase_device.pax",
            "showcase_device.rs",
            "runtime_section.pax",
        ));
        let mut gallery = sources!(
            "feature_gallery/",
            "gallery.pax",
            "marquee.pax",
            "card.pax",
            "field_tag.pax",
            "mod.rs",
        );
        gallery.extend(sources!(
            "../../examples/fixtures/watercolor/src/",
            "confluence.pax",
            "wash.wgsl",
        ));
        self.feature_gallery_sources.set(gallery);
        let mut steerable = sources!(
            "",
            "steerable_section.pax",
            "steerable_section.rs",
            "steerable_title.pax",
            "selection_box.pax",
            "prompt_bubble.pax",
        );
        steerable.extend(sources!("../../pax-std/src/shaders/", "scales.wgsl"));
        self.steerable_sources.set(steerable);
        self.open_source_sources.set(sources!(
            "",
            "open_source_section.pax",
            "acrostic.pax",
            "acrostic.rs",
            "acrostic_row.pax",
        ));
        self.resource_sources.set(sources!(
            "",
            "resource_section.pax",
            "get_started.pax",
            "get_started.rs",
            "wave_action.pax",
            "hero_curtain.pax",
        ));
    }
}

#[cfg(test)]
mod content_tests {
    #[test]
    fn homepage_pairs_examples_in_the_agreed_editorial_order() {
        let page = include_str!("home_page.pax");
        let sections = [
            "<HeroSection",
            "<AuthoringSection",
            "<RuntimeSection",
            "<FeatureGallery",
            "<SteerableSection",
            "<PortalSection",
            "<OpenSourceSection",
            "<ResourceSection",
        ];
        let positions: Vec<_> = sections
            .iter()
            .map(|section| {
                assert_eq!(page.matches(section).count(), 1);
                page.find(section).unwrap()
            })
            .collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(page.contains("open=bind:self.authoring_source_open"));
        assert!(page.contains("source_open=bind:self.authoring_source_open"));
        let steerable = include_str!("steerable_section.pax");
        assert!(steerable.contains("<GetStarted"));
        assert!(steerable.contains("ai=true hide_tabs=true"));
        assert!(!page.contains("<FrameworkSection"));
    }

    #[test]
    fn get_started_actions_lead_directly_to_the_footer() {
        let resources = include_str!("resource_section.pax");
        assert!(!resources.contains("<FrameworkSection"));
        let links = resources.find("[Docs](https://docs.pax.dev/)").unwrap();
        let snippet = resources.find("<GetStarted").unwrap();
        for label in ["Get Started", "GitHub"] {
            let action = resources.find(&format!("label=\"{label}\"")).unwrap();
            assert!(snippet < action && action < links);
        }
        assert!(!resources.contains("Browse examples"));
    }

    #[test]
    fn install_is_in_the_hero_and_removed_copy_stays_removed() {
        let hero = include_str!("hero_section.pax");
        let footer = include_str!("resource_section.pax");
        assert_eq!(hero.matches("<GetStarted").count(), 1);
        assert_eq!(footer.matches("<GetStarted").count(), 1);
        assert!(include_str!("get_started.pax").contains("cargo install pax-cli"));
        assert!(!footer.contains("Pax targets"));
        assert!(!hero.contains("(alpha)"));
        assert!(!hero.contains("Other targets are in beta."));
        assert!(!hero.contains("This website was built in Pax"));
        assert!(!include_str!("authoring_section.pax").contains("artificial minds"));
    }
}
