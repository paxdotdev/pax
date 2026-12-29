use pax_kit::NodeContext;

// Measure against the space a reader actually sees, independent of the
// animated nav's current pose. Leave the same breathing room at both ends.
#[derive(Clone, Copy)]
pub(crate) struct ReadingArea {
    pub top: f64,
    pub bottom: f64,
}

impl ReadingArea {
    pub fn from_context(ctx: &NodeContext) -> Self {
        let (nav, bottom) = ctx
            .with_store(|nav: &mut crate::site_shell::LogoNavigation| {
                (nav.nav_bottom.get(), nav.safe_bottom.get())
            })
            .unwrap_or_default();
        Self::new(ctx.viewport.get().height, nav, bottom)
    }

    pub fn new(viewport: f64, nav: f64, safe_bottom: f64) -> Self {
        let available = (viewport - nav - safe_bottom).max(0.);
        let gap = (available * 0.04).min(32.);
        Self {
            top: nav + gap,
            bottom: nav + available - gap,
        }
    }

    pub fn height(self) -> f64 {
        self.bottom - self.top
    }

    // Account for ancestor clips as well as the margins around the reading area.
    pub fn intersects(self, sample: pax_kit::ViewportProximitySnapshot) -> bool {
        sample
            .viewport_intersection
            .is_some_and(|visible| visible.y0.max(self.top) < visible.y1.min(self.bottom))
    }

    // Measure the stationary frame, not the animated paper or hardware.
    // On short screens use the most that can fit as the full extent.
    pub fn fraction(self, top: f64, height: f64) -> Option<f64> {
        let available = self.height();
        if !top.is_finite()
            || !height.is_finite()
            || !available.is_finite()
            || height <= 0.
            || available <= 0.
        {
            return None;
        }
        let visible = (top + height).min(self.bottom) - top.max(self.top);
        Some((visible / height.min(available)).clamp(0., 1.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_area_measures_both_edges_and_waits_for_valid_layout() {
        let area = ReadingArea {
            top: 80.,
            bottom: 680.,
        };
        for height in [240_f64, 400., 800.] {
            let extent = height.min(area.height());
            for from_top in [true, false] {
                let at = |fraction| {
                    let visible = fraction * extent;
                    let top = if from_top {
                        area.top + visible - height
                    } else {
                        area.bottom - visible
                    };
                    area.fraction(top, height).unwrap()
                };
                assert_eq!(at(-0.1), 0.);
                assert_eq!(at(0.50), 0.50);
                assert_eq!(at(0.70), 0.70);
                assert_eq!(at(1.), 1.);
            }
        }
        assert_eq!(area.fraction(80., 0.), None);
        assert_eq!(area.fraction(f64::NAN, 240.), None);
        assert_eq!(area.fraction(0., f64::INFINITY), None);
        assert_eq!(ReadingArea::new(0., 56., 0.).fraction(0., 240.), None);
    }
}
