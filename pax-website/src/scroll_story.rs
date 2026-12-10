/// Stable chapter geometry and local clocks. Animated children never feed back
/// into these extents; changing scroll direction simply samples an earlier pose.
pub struct OpeningStory {
    pub hero_span: f64,
    pub authoring_span: f64,
    pub runtime_span: f64,
    pub runtime_progress: f64,
}

impl OpeningStory {
    pub fn sample(
        scroll: f64,
        viewport: (f64, f64),
        hero: f64,
        authoring: f64,
        runtime: f64,
    ) -> Self {
        let height = viewport.1.max(1.0);
        // Reserve space before staged mounting. Once the language section is
        // measured, its bottom margin determines where the runtime section starts.
        let hero_span = height.max(if hero > 0.0 { hero } else { 580.0 });
        let editorial_floor = 1.5 * height;
        let authoring_span = if authoring > 0.0 {
            authoring
        } else {
            editorial_floor.max(640.0)
        };
        let runtime_span = if runtime > 0.0 {
            runtime.max(400.0)
        } else {
            crate::runtime_section::pending_section_height(viewport.0)
        }.max(editorial_floor);
        let scroll = scroll.max(0.0);
        Self {
            hero_span,
            authoring_span,
            runtime_span,
            runtime_progress: section_progress(
                scroll,
                height,
                hero_span + authoring_span,
                runtime_span,
            ),
        }
    }
}

/// Map a chapter's approach and departure to a local 0–100 timeline. This is
/// stateless: jumping, reversing, or resizing cannot leave a stale animation.
pub fn section_progress(scroll: f64, viewport_height: f64, top: f64, height: f64) -> f64 {
    let viewport_height = viewport_height.max(1.0);
    let start = top - viewport_height * 0.90;
    let end = top + height.max(1.0) - viewport_height * 0.30;
    ((scroll.max(0.0) - start) / (end - start)).clamp(0.0, 1.0) * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_never_changes_extents_and_reverse_sampling_is_deterministic() {
        let base = OpeningStory::sample(0.0, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
        for scroll in [-100.0, 400.0, 800.0, 1400.0, 10_000.0, 800.0, 0.0] {
            let scene = OpeningStory::sample(scroll, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
            assert_eq!(scene.hero_span, base.hero_span);
            assert_eq!(scene.authoring_span, base.authoring_span);
            assert_eq!(scene.runtime_span, base.runtime_span);
            assert!((0.0..=100.0).contains(&scene.runtime_progress));
        }
        let arrival = OpeningStory::sample(420.0, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
        assert_eq!(arrival.runtime_progress, 0.0);
        let arrival = OpeningStory::sample(1600.0, (1280.0, 720.0), 800.0, 1000.0, 1400.0);
        assert!(arrival.runtime_progress > 0.0 && arrival.runtime_progress < 50.0);
    }

    #[test]
    fn reserve_known_showcase_height_until_the_live_preview_is_measured() {
        let span = |width, measured| {
            OpeningStory::sample(0., (width, 600.), 600., 640., measured).runtime_span
        };
        assert_eq!(span(1100., 0.), 900.);
        assert_eq!(span(390., 0.), 900.);
        assert_eq!(span(1100., 613.), 900.);
        assert_eq!(span(1100., 1336.), 1336., "wrapped content can exceed the floor");
    }

    #[test]
    fn measured_language_section_fits_its_content_on_a_tall_viewport() {
        let scene = OpeningStory::sample(0.0, (1280.0, 1600.0), 800.0, 1000.0, 1400.0);
        assert_eq!(scene.hero_span, 1600.0);
        assert_eq!(scene.authoring_span, 1000.0);
        assert_eq!(scene.runtime_span, 2400.0);
    }

    #[test]
    fn paxflix_clock_tracks_the_language_sections_reflow() {
        let before = OpeningStory::sample(2300.0, (1280.0, 720.0), 800.0, 1500.0, 1400.0);
        let after = OpeningStory::sample(2700.0, (1280.0, 720.0), 800.0, 1900.0, 1400.0);
        assert_eq!(before.runtime_progress, after.runtime_progress);
        assert_eq!(before.runtime_span, after.runtime_span);
        let minimum = OpeningStory::sample(0.0, (390.0, 844.0), 800.0, 0.0, 1400.0);
        assert_eq!(minimum.authoring_span, 1266.0);
    }

    #[test]
    fn later_chapters_have_independent_clamped_reversible_clocks() {
        let sample = |y| section_progress(y, 800.0, 2000.0, 1200.0);
        assert_eq!(sample(0.0), 0.0);
        assert_eq!(sample(4000.0), 100.0);
        let midway = sample(2100.0);
        assert!((35.0..65.0).contains(&midway));
        assert!(sample(1800.0) < midway);
        assert_eq!(sample(2100.0), midway);
        assert!(section_progress(0.0, 0.0, 0.0, 0.0).is_finite());
    }
}
