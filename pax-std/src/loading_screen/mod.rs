//! Standard loading experience, authored with the same context as custom loaders.

#[allow(unused_imports)] // Component paths used by the Pax template compiler.
use crate::{Button, Group, LogoBackgroundMode, Rectangle, StaticPaxLogo, Text};
use pax_engine::api::*;
use pax_engine::*;

/// The standard Pax logo and loading bar on black.
///
/// Use directly in a Deferred, Router, Route or runnable template, or inside
/// a custom Loader. For standalone Web startup and unambiguous full-page
/// routes, the generated HTML can show the first 15% before Pax draws.
/// The logo can emit `@replay` in a preview without restarting the download.
#[pax]
#[engine_import_path("pax_engine")]
#[file("loading_screen/loader_pax.pax")]
pub struct LoaderPax {}

impl LoaderPax {
    pub fn replay(&mut self, ctx: &NodeContext, _event: Event<Click>) {
        // A preview can bind this action; normal startup has no replay binding.
        let _ = ctx.dispatch_event("replay");
    }
}

/// A centered 184 × 5 loading bar. Requires the inherited `@loader` scope.
///
/// Use directly in a Deferred, Router or Route, or inside a custom Loader.
/// A runnable can also use `<LoaderBasic/>` with its default settings.
/// Set `background=TRANSPARENT` to show artwork behind the bar. An
/// indeterminate stage shows activity. The 250 ms exit fills the remaining
/// width and fades the surface. Retry is shown only when supported.
#[pax]
#[engine_import_path("pax_engine")]
#[custom(Default)]
#[file("loading_screen/loader_basic.pax")]
pub struct LoaderBasic {
    /// Solid surface behind the bar. Defaults to black.
    pub background: Property<Color>,
    /// Visual fill before the authored exit.
    pub display_fraction: Property<f64>,
}

impl Default for LoaderBasic {
    fn default() -> Self {
        Self {
            background: Property::new(Color::BLACK),
            display_fraction: Property::default(),
        }
    }
}

impl LoaderBasic {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        let Some(loading) = ctx.loader() else { return };
        let fraction = self.display_fraction.local();
        ctx.watch(&loading.observe(), move |previous, current| {
            let Some(state) = current else { return };
            let last = fraction.get();
            let previous_attempt = previous.flatten().map(|s| s.attempt);
            let next = bar_fraction(&state, previous_attempt, last);
            if last != next {
                fraction.set(next);
            }
        });
    }
}

// Instantiated directly by the cartridge on failure for an otherwise
// silent boundary. An ordinary successful load pays no mount or input cost.
#[doc(hidden)]
#[pax]
#[engine_import_path("pax_engine")]
#[file("loading_screen/loader_failure.pax")]
pub struct LoaderFailure {
    pub panel_width: Property<f64>,
    pub panel_height: Property<f64>,
    pub compact: Property<bool>,
}

impl LoaderFailure {
    pub fn on_mount(&mut self, ctx: &NodeContext) {
        // A pending panel can resize independently of the viewport. Keep
        // the native Retry hit target inside its owner, even in a short row.
        let width = self.panel_width.local();
        let height = self.panel_height.local();
        let compact = self.compact.local();
        ctx.watch(&ctx.bounds_self, move |_, (w, h)| {
            width.set_if_neq(w.clamp(0., 184.));
            height.set_if_neq(h.clamp(0., 68.));
            compact.set_if_neq(w < 184. || h < 68.);
        });
    }

    pub fn retry(&mut self, ctx: &NodeContext, _event: Event<ButtonClick>) {
        if let Some(loading) = ctx.loader() {
            loading.retry();
        }
    }
}

// Keep the visual estimate local to this component. Readiness and byte progress
// remain authoritative host state; only the authored exit may finish the bar.
fn bar_fraction(state: &LoaderState, previous_attempt: Option<u64>, last: f64) -> f64 {
    // A failure and retry can coalesce into a single observation.
    let previous = if previous_attempt == Some(state.attempt) {
        last
    } else {
        0.
    };
    // Match the maximum fill in the compiler's default-loader.html. A
    // cached bootstrap can hand off early without delaying the download.
    const BOOTSTRAP: f64 = 0.15;
    const DOWNLOAD_SHARE: f64 = 0.67;
    const ACTIVITY_HEADROOM: f64 = 0.05;
    let elapsed = state.stage_elapsed_ms as f64;
    let activity = elapsed / (elapsed + 3000.0);
    let target = match state.stage {
        LoaderStage::Downloading => state
            .download
            .percent()
            .map(|percent| percent.0.to_float() / 100.)
            .map(|fraction| BOOTSTRAP + (DOWNLOAD_SHARE - BOOTSTRAP) * fraction)
            .unwrap_or(BOOTSTRAP + (DOWNLOAD_SHARE - BOOTSTRAP - ACTIVITY_HEADROOM) * activity),
        LoaderStage::Preparing => {
            let progress = state
                .mount
                .percent
                .as_ref()
                .map(|p| p.0.to_float() / 100.)
                .unwrap_or(activity);
            let start =
                if state.kind == LoaderKind::Application || state.download.total_bytes.is_some() {
                    DOWNLOAD_SHARE
                } else {
                    0.
                };
            start + (1.0 - ACTIVITY_HEADROOM - start) * progress
        }
        // Freeze the base width so @out can fill the remainder smoothly.
        LoaderStage::Ready | LoaderStage::Revealing => previous,
        LoaderStage::Active => 1.0,
        LoaderStage::Failed | LoaderStage::Cancelled => previous,
    };
    previous.max(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_preparation_does_not_reserve_a_download() {
        let mut state = LoaderState {
            kind: LoaderKind::Route,
            stage: LoaderStage::Preparing,
            ..Default::default()
        };
        assert_eq!(bar_fraction(&state, None, 0.), 0.);
        state.mount.percent = Some(Percent(50.0.into()));
        let half = bar_fraction(&state, Some(0), 0.);
        assert_eq!(half, 0.475);
        state.stage = LoaderStage::Revealing;
        assert_eq!(bar_fraction(&state, Some(0), half), half);
    }

    #[test]
    fn download_and_preparation_share_a_monotonic_fill_with_room_for_exit() {
        let mut state = LoaderState::default();
        state.download.total_bytes = Some(100);
        assert_eq!(bar_fraction(&state, None, 0.), 0.15);
        state.download.received_bytes = 50;
        let half = bar_fraction(&state, Some(0), 0.15);
        assert!((half - 0.41).abs() < f64::EPSILON);
        state.download.received_bytes = 100;
        let mut previous = bar_fraction(&state, Some(0), half);
        assert_eq!(previous, 0.67);
        state.stage = LoaderStage::Preparing;
        assert_eq!(bar_fraction(&state, Some(0), previous), 0.67);
        for millis in [200, 1100, 3100, 10100, 600100] {
            state.stage_elapsed_ms = millis;
            let next = bar_fraction(&state, Some(0), previous);
            assert!(next > previous && next < 0.95);
            previous = next;
        }
        for stage in [LoaderStage::Ready, LoaderStage::Revealing] {
            state.stage = stage;
            assert_eq!(bar_fraction(&state, Some(0), previous), previous);
        }
        state.stage = LoaderStage::Active;
        assert_eq!(bar_fraction(&state, Some(0), previous), 1.0);
    }

    #[test]
    fn unknown_download_never_recedes_when_a_total_arrives() {
        let mut state = LoaderState {
            stage_elapsed_ms: 3000,
            ..Default::default()
        };
        let activity = bar_fraction(&state, None, 0.);
        assert!(activity > 0.15 && activity < 0.67);
        state.download.total_bytes = Some(100);
        state.download.received_bytes = 1;
        assert_eq!(bar_fraction(&state, Some(0), activity), activity);
        state.stage = LoaderStage::Failed;
        assert_eq!(bar_fraction(&state, Some(0), activity), activity);
    }

    #[test]
    fn retry_resets_even_if_the_watch_missed_the_failure() {
        let state = LoaderState {
            attempt: 1,
            ..Default::default()
        };
        assert_eq!(bar_fraction(&state, Some(0), 0.62), 0.15);
        assert_eq!(bar_fraction(&state, Some(1), 0.62), 0.62);
    }
}
