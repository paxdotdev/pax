#![allow(unused_imports)]

use crate::{example_sources::sources, home_page::SourceSheet, SiteTheme};
use crate::{ArtStudy, FeaturePoster, Redo};
use calculator::Calculator;
use circuit_board::CircuitBoard;
use led_oscilloscope::LedOscilloscope;
use living_quilt::Example as LivingQuilt;
use pax_kit::*;
use paxflix::Paxflix;

#[pax]
#[file("not_found_page.pax")]
pub struct NotFoundPage {
    pub light_mode: Property<bool>,
}

/// Source tabs for the mounted demo.
#[pax]
pub enum Demo {
    #[default]
    Paxflix,
    Calculator,
    Oscilloscope,
    Art,
    CircuitBoard,
    Redo,
    LivingQuilt,
    PrintRoom,
}

#[pax]
#[file("demo_page.pax")]
pub struct DemoPage {
    pub demo: Property<Demo>,
    pub title: Property<String>,
    pub light_mode: Property<bool>,
    pub source_open: Property<bool>,
    pub source_expanded: Property<bool>,
    pub selected_source: Property<usize>,
    pub source_sheets_mounted: Property<usize>,
    pub source_title: Property<String>,
    pub sources: Property<Vec<ExampleSource>>,
    pub safe_top: Property<f64>,
    pub safe_bottom: Property<f64>,
    pub safe_left: Property<f64>,
    pub safe_right: Property<f64>,
}

impl DemoPage {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let demo = self.demo.get();
        let (section, title) = match demo {
            Demo::Paxflix => ("paxflix", "Paxflix"),
            Demo::Calculator => ("calculator", "Calculator"),
            Demo::Oscilloscope => ("oscilloscope", "LED Oscilloscope"),
            Demo::Art => ("art", "Let software be art"),
            Demo::CircuitBoard => ("circuit-board", "CircuitBoard"),
            Demo::Redo => ("redo", "Redo"),
            Demo::LivingQuilt => ("living-quilt", "Living Quilt"),
            Demo::PrintRoom => ("print-room", "After Hours"),
        };
        crate::analytics::watch_drawer(ctx, &self.source_open, section);
        self.source_title.set(title.into());
    }
}

pub(crate) fn reduced_motion(ctx: &NodeContext) -> bool {
    ctx.with_store(|motion: &mut crate::site_theme::ReducedMotion| motion.0.get())
        .unwrap_or(false)
}

// Keep include_str! inputs behind the page descriptor. Dispatching on Demo
// in the shared chrome links every example's source into every destination.
macro_rules! page_sources {
    ($page:ident, $sources:expr) => {
        impl Default for $page {
            fn default() -> Self {
                Self {
                    light_mode: Property::default(),
                    sources: Property::new($sources),
                }
            }
        }
    };
}

#[pax]
#[custom(Default)]
#[file("paxflix_page.pax")]
pub struct PaxflixPage {
    pub light_mode: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
}

page_sources!(
    PaxflixPage,
    sources!(
        "../../examples/paxflix/src/",
        ["lib", "movie_shelf", "movie_card"],
    )
);

#[pax]
#[custom(Default)]
#[file("calculator_page.pax")]
pub struct CalculatorPage {
    pub light_mode: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
}

page_sources!(
    CalculatorPage,
    sources!(
        "../../examples/calculator/src/",
        ["lib", "key"],
        "model.rs",
        "graph.rs",
    )
);

#[pax]
#[custom(Default)]
#[file("playground_page.pax")]
pub struct PlaygroundPage {
    pub light_mode: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
}

page_sources!(
    PlaygroundPage,
    sources!(
        "../../examples/led-oscilloscope/src/",
        ["lib", "knob"],
        "display.rs",
        "foreground.rs",
    )
);

#[pax]
#[custom(Default)]
#[file("art_page.pax")]
pub struct ArtPage {
    pub light_mode: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
}

page_sources!(
    ArtPage,
    sources!("../../pax-film/art/src/", ["lib"], "art_wash.wgsl")
);

#[pax]
#[custom(Default)]
#[file("circuit_board_page.pax")]
pub struct CircuitBoardPage {
    pub light_mode: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
}

page_sources!(
    CircuitBoardPage,
    sources!(
        "../../examples/fixtures/circuit-board/src/",
        ["circuit_board", "circuit_package"],
        "circuit_motion.rs",
        "circuit_layout.rs",
        "circuit_traffic.rs",
    )
);

#[pax]
#[custom(Default)]
#[file("redo_page.pax")]
pub struct RedoPage {
    pub light_mode: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
}

page_sources!(RedoPage, sources!("", ["redo"]));

#[pax]
#[custom(Default)]
#[file("living_quilt_page.pax")]
pub struct LivingQuiltPage {
    pub light_mode: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
}

page_sources!(
    LivingQuiltPage,
    sources!(
        "../../examples/living-quilt/src/",
        ["lib", "quilt_tile", "quilt_panel"],
        "wave.rs",
    )
);

#[pax]
#[custom(Default)]
#[file("print_room_page.pax")]
pub struct PrintRoomPage {
    pub light_mode: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
}

page_sources!(
    PrintRoomPage,
    sources!("feature_gallery/", ["feature_poster"], "instrument_ink.pax")
);

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn demo_drawers_lead_with_the_scene_and_keep_its_defining_interaction() {
        for (files, highlight) in [
            (PaxflixPage::default().sources.get(), "movie_shelf.pax"),
            (CalculatorPage::default().sources.get(), "graph.rs"),
            (PlaygroundPage::default().sources.get(), "display.rs"),
            (ArtPage::default().sources.get(), "art_wash.wgsl"),
            (
                CircuitBoardPage::default().sources.get(),
                "circuit_motion.rs",
            ),
            (RedoPage::default().sources.get(), "redo.rs"),
            (LivingQuiltPage::default().sources.get(), "wave.rs"),
            (PrintRoomPage::default().sources.get(), "instrument_ink.pax"),
        ] {
            let labels: BTreeSet<_> = files.iter().map(|file| file.label.as_str()).collect();
            crate::example_sources::assert_paired_tabs(&files);
            assert!(labels.contains(highlight), "missing {highlight}");
            assert_eq!(
                labels.len(),
                files.len(),
                "duplicate source tabs: {labels:?}"
            );
            assert!(files.len() <= 7, "keep the tab list focused: {labels:?}");
            for file in &files {
                assert!(!file.code.trim().is_empty());
                assert!(matches!(file.language.as_str(), "pax" | "rust" | "wgsl"));
            }
        }
    }
}
