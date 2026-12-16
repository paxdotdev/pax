//! Canonical logical-to-physical backing contract for both planning and allocation.

use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug)]
struct DensityState {
    owner: Option<u32>,
    density: [f64; 2],
    target: [f64; 2],
    since: f64,
}

/// Grow immediately at display-quality density, but wait for a stable scale
/// before shrinking (normally 500 ms, up to 750 ms during scroll preparation).
/// Logarithmic upward quantization bounds extra density to
/// about 4.5% and makes rotation/floating-point noise allocation-inert.
#[derive(Default)]
pub struct RasterDensityTracker {
    layers: BTreeMap<usize, DensityState>,
}

impl RasterDensityTracker {
    pub fn observe(
        &mut self,
        layer: usize,
        owner: Option<u32>,
        density: [f64; 2],
        now: f64,
    ) -> ([f64; 2], bool) {
        self.observe_during_scroll(layer, owner, density, now, false)
    }

    #[doc(hidden)]
    pub fn observe_during_scroll(
        &mut self,
        layer: usize,
        owner: Option<u32>,
        density: [f64; 2],
        now: f64,
        defer_shrink: bool,
    ) -> ([f64; 2], bool) {
        // Include whole display densities in the upward buckets. Otherwise an
        // unscaled 3× surface rasterizes at ~3.084× and the browser resamples
        // it back to the physical pixel grid, even at rest.
        let target = density.map(|v| {
            let logarithmic = 2.0_f64.powf((v.log2() * 16.0 - 1e-9).ceil() / 16.0);
            logarithmic.min((v * (1.0 - 1e-12)).ceil())
        });
        let s = self.layers.entry(layer).or_insert(DensityState {
            owner,
            density: target,
            target,
            since: now,
        });
        if s.owner != owner || now < s.since {
            *s = DensityState {
                owner,
                density: target,
                target,
                since: now,
            };
        }
        if s.target != target {
            s.target = target;
            s.since = now;
        }
        for axis in 0..2 {
            s.density[axis] = s.density[axis].max(target[axis]);
        }
        // A scroll-driven zoom can start just as the initial shrink falls
        // due. Keep the grid for at most one extra motion tail, without
        // restarting the timer or delaying higher resolution.
        let wait_ms = if defer_shrink { 750.0 } else { 500.0 };
        if now - s.since >= wait_ms {
            s.density = target;
        }
        (s.density, s.density != target)
    }

    pub fn retain(&mut self, layers: &HashSet<usize>) {
        self.layers.retain(|id, _| layers.contains(id));
    }

    /// Discard shrink hysteresis when excess retained density prevents visible
    /// coverage from fitting. The current quantized target still supplies full
    /// display quality; only density kept for allocation reuse is released.
    pub fn release_excess_density(&mut self) -> bool {
        let mut changed = false;
        for state in self.layers.values_mut() {
            if state.density != state.target {
                state.density = state.target;
                changed = true;
            }
        }
        changed
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SurfaceMetrics {
    pub logical_width: f32,
    pub logical_height: f32,
    pub surface_width: u32,
    pub surface_height: u32,
    pub dpr: [f32; 2],
    pub density_clamped: bool,
}

/// Size a backing at the projected display density, including densities below
/// one for minified content. Only a backend hard limit may reduce that density.
pub fn projected_surface_metrics(
    width: f64,
    height: f64,
    density: [f64; 2],
    limit: u32,
) -> SurfaceMetrics {
    let requested = [
        (width * density[0]).ceil().max(1.0),
        (height * density[1]).ceil().max(1.0),
    ];
    let backing = requested.map(|v| v.min(limit.max(1) as f64) as u32);
    installed_surface_metrics(
        width,
        height,
        backing,
        requested[0] > backing[0] as f64 || requested[1] > backing[1] as f64,
    )
}

/// Allocation consumes the already planned physical size; it must not apply
/// display scale a second time or reconstruct it from a different snapshot.
pub fn installed_surface_metrics(
    width: f64,
    height: f64,
    backing: [u32; 2],
    density_clamped: bool,
) -> SurfaceMetrics {
    SurfaceMetrics {
        logical_width: width as f32,
        logical_height: height as f32,
        surface_width: backing[0],
        surface_height: backing[1],
        dpr: [
            (backing[0] as f64 / width) as f32,
            (backing[1] as f64 / height) as f32,
        ],
        density_clamped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_ancestor_can_delay_only_a_due_shrink() {
        let mut tracker = RasterDensityTracker::default();
        let mut sample =
            |now, moving, density| tracker.observe_during_scroll(0, Some(1), density, now, moving);
        sample(0., false, [1.; 2]);
        sample(1., false, [0.5; 2]);
        assert_eq!(sample(501., true, [0.5; 2]), ([1.; 2], true));
        assert_eq!(sample(502., false, [0.5; 2]), ([0.5; 2], false));
        assert_eq!(sample(503., true, [2.; 2]), ([2.; 2], false));
        sample(504., true, [1.; 2]);
        assert_eq!(sample(1253., true, [1.; 2]), ([2.; 2], true));
        assert_eq!(sample(1254., true, [1.; 2]), ([1.; 2], false));
        sample(1255., true, [0.5; 2]);
        assert!(tracker.release_excess_density());
        assert_eq!(
            tracker.observe_during_scroll(0, Some(1), [0.5; 2], 1256., true),
            ([0.5; 2], false)
        );
    }

    #[test]
    fn minification_is_not_a_quality_fallback() {
        let s = projected_surface_metrics(1000.0, 500.0, [0.5, 0.25], 4096);
        assert_eq!([s.surface_width, s.surface_height], [500, 125]);
        assert_eq!(s.dpr, [0.5, 0.25]);
        assert!(!s.density_clamped);
    }

    #[test]
    fn fractional_sizes_round_up_and_allocation_is_identical() {
        let s = projected_surface_metrics(100.1, 60.3, [1.25, 1.5], 4096);
        assert_eq!([s.surface_width, s.surface_height], [126, 91]);
        let allocated = installed_surface_metrics(
            100.1,
            60.3,
            [s.surface_width, s.surface_height],
            s.density_clamped,
        );
        assert_eq!(s.dpr, allocated.dpr);
    }

    #[test]
    fn hardware_limits_are_explicit() {
        let s = projected_surface_metrics(3000.0, 100.0, [2.0, 2.0], 4096);
        assert!(s.density_clamped);
        assert_eq!([s.surface_width, s.surface_height], [4096, 200]);
    }

    #[test]
    fn density_grows_without_delay_and_shrinks_only_after_stability() {
        let mut t = RasterDensityTracker::default();
        assert_eq!(t.observe(1, Some(2), [2.0; 2], 0.0), ([2.0; 2], false));
        assert_eq!(t.observe(1, Some(2), [1.0; 2], 10.0), ([2.0; 2], true));
        assert_eq!(t.observe(1, Some(2), [1.0; 2], 509.0), ([2.0; 2], true));
        assert_eq!(t.observe(1, Some(2), [1.0; 2], 510.0), ([1.0; 2], false));
        assert_eq!(t.observe(1, Some(2), [4.0; 2], 520.0), ([4.0; 2], false));
        assert_eq!(t.observe(1, Some(3), [0.5; 2], 530.0), ([0.5; 2], false));
    }

    #[test]
    fn floating_point_noise_does_not_increase_density() {
        let mut t = RasterDensityTracker::default();
        assert_eq!(
            t.observe(1, None, [2.0 + 1e-14, 2.0 - 1e-14], 0.0),
            ([2.0; 2], false)
        );
        let (density, _) = t.observe(1, None, [2.2; 2], 1.0);
        assert!(density[0] >= 2.2 && density[0] < 2.2 * 1.045);
        t.retain(&HashSet::new());
        assert_eq!(t.observe(1, None, [0.5; 2], 2.0), ([0.5; 2], false));
    }

    #[test]
    fn native_triple_density_is_an_exact_monotone_bucket() {
        for v in [2.99, 3.0, 3.0 + 1e-14] {
            assert_eq!(
                RasterDensityTracker::default()
                    .observe(0, None, [v; 2], 0.)
                    .0,
                [3.; 2]
            );
        }
        assert!(
            RasterDensityTracker::default()
                .observe(0, None, [3.01; 2], 0.)
                .0[0]
                >= 3.01
        );
    }

    #[test]
    fn near_plane_recovery_can_release_excess_density_without_losing_quality() {
        let mut tracker = RasterDensityTracker::default();
        tracker.observe(1, Some(1), [100.; 2], 0.);
        let requested = [2.2, 1.4];
        let (held, pending) = tracker.observe(1, Some(1), requested, 16.);
        assert!(pending);
        assert!(held[0] * held[1] * 540. * 170. > 64. * 1024. * 1024.);
        assert!(tracker.release_excess_density());
        let (actual, pending) = tracker.observe(1, Some(1), requested, 16.);
        assert!(!pending);
        for axis in 0..2 {
            assert!(actual[axis] >= requested[axis]);
            assert!(actual[axis] < requested[axis] * 1.045);
        }
        assert!(actual[0] * actual[1] * 540. * 170. < 64. * 1024. * 1024.);
        assert!(!tracker.release_excess_density());
    }
}
