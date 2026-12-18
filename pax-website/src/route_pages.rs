#![allow(unused_imports)]

use crate::{example_sources::sources, home_page::SourceSheet, SiteTheme};
use calculator::Calculator;
use led_oscilloscope::LedOscilloscope;
use pax_kit::*;
use paxflix::Paxflix;

#[pax]
#[file("not_found_page.pax")]
pub struct NotFoundPage {
    pub light_mode: Property<bool>,
}

/// Keep the source tabs specific to the mounted demo, not the website shell.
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
        self.sources.set(demo.sources());
    }
}

pub(crate) fn reduced_motion(ctx: &NodeContext) -> bool {
    ctx.with_store(|motion: &mut crate::site_theme::ReducedMotion| motion.0.get())
        .unwrap_or(false)
}

/// Full-page demo, entered through a document navigation on web so its only
/// Paxflix instance participates in the initial yielded mount.
#[pax]
#[file("paxflix_page.pax")]
pub struct PaxflixPage {
    pub light_mode: Property<bool>,
}

#[pax]
#[file("calculator_page.pax")]
pub struct CalculatorPage {
    pub light_mode: Property<bool>,
}

#[pax]
#[file("playground_page.pax")]
pub struct PlaygroundPage {
    pub light_mode: Property<bool>,
}

impl Demo {
    pub(crate) fn sources(&self) -> Vec<ExampleSource> {
        match self {
            Self::Paxflix => sources!(
                "../../examples/paxflix/src/",
                "lib.pax",
                "lib.rs",
                "movie_shelf.pax",
                "movie_shelf.rs",
                "movie_card.pax",
                "movie_card.rs",
            ),
            Self::Calculator => sources!(
                "../../examples/calculator/src/",
                "lib.pax",
                "lib.rs",
                "key.pax",
                "key.rs",
                "model.rs",
                "graph.rs",
            ),
            Self::Oscilloscope => sources!(
                "../../examples/led-oscilloscope/src/",
                "lib.pax",
                "lib.rs",
                "knob.pax",
                "knob.rs",
                "display.rs",
                "foreground.rs",
            ),
            Self::Art => sources!(
                "../../pax-film/art/src/",
                "art.pax",
                "lib.rs",
                "art_wash.wgsl",
            ),
            Self::CircuitBoard => sources!(
                "../../examples/fixtures/circuit-board/src/",
                "circuit_board.pax",
                "circuit_board.rs",
                "circuit_motion.rs",
                "circuit_package.pax",
                "circuit_layout.rs",
                "circuit_traffic.rs",
            ),
            Self::Redo => sources!("", "redo.pax", "redo.rs"),
            Self::LivingQuilt => sources!(
                "../../examples/living-quilt/src/",
                "lib.pax",
                "lib.rs",
                "wave.rs",
                "quilt_tile.rs",
                "quilt_panel.pax",
                "quilt_panel.rs",
            ),
            Self::PrintRoom => sources!(
                "feature_gallery/",
                "feature_poster.pax",
                "instrument_ink.pax"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Demo;
    use std::collections::BTreeSet;

    #[test]
    fn demo_drawers_lead_with_the_scene_and_keep_its_defining_interaction() {
        for (demo, highlight) in [
            (Demo::Paxflix, "movie_shelf.pax"),
            (Demo::Calculator, "graph.rs"),
            (Demo::Oscilloscope, "display.rs"),
            (Demo::Art, "art_wash.wgsl"),
            (Demo::CircuitBoard, "circuit_motion.rs"),
            (Demo::Redo, "redo.rs"),
            (Demo::LivingQuilt, "wave.rs"),
            (Demo::PrintRoom, "instrument_ink.pax"),
        ] {
            let files = demo.sources();
            let labels: BTreeSet<_> = files.iter().map(|file| file.label.as_str()).collect();
            assert_eq!(files[0].language, "pax");
            assert!(labels.contains(highlight), "missing {highlight}");
            assert_eq!(
                labels.len(),
                files.len(),
                "duplicate source tabs: {labels:?}"
            );
            assert!(files.len() <= 6, "keep the tab list focused: {labels:?}");
            for file in &files {
                assert!(!file.code.trim().is_empty());
                assert!(matches!(file.language.as_str(), "pax" | "rust" | "wgsl"));
            }
        }
    }
}
