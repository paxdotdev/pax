use super::*;
use std::{cell::RefCell, collections::VecDeque};

impl LocalProperty<f64> {
    /// Derives a presentation value that spreads each change over `duration`.
    ///
    /// The first sample is exact. Changes overlap instead of queueing, and the
    /// final sample is exact after one duration without input. Milliseconds and
    /// seconds use elapsed time. Frames use the application's frame clock.
    /// A nonpositive or nonfinite duration passes the source through directly.
    /// The derived property stops observing the clock when it settles.
    ///
    /// Keep layout, hit testing and trigger decisions on the original value.
    ///
    /// ```
    /// use pax_runtime_api::{Duration, LocalProperty};
    /// let scroll_y = LocalProperty::new(240.0);
    /// let painted_y = scroll_y.smooth(Duration::ms(90));
    /// assert_eq!(painted_y.get(), 240.0);
    /// ```
    pub fn smooth(&self, duration: Duration) -> Self {
        self.smoothing(duration, None)
    }

    /// Like [`smooth`](Self::smooth), but while `enabled` is false, immediately
    /// follows the source and forgets pending motion. Use this to settle hidden
    /// content or honor a reduced-motion preference without replaying it later.
    pub fn smooth_while(&self, duration: Duration, enabled: &LocalProperty<bool>) -> Self {
        self.smoothing(duration, Some(enabled.clone()))
    }

    fn smoothing(&self, duration: Duration, enabled: Option<LocalProperty<bool>>) -> Self {
        let (clock, span) = if duration.is_frame_based() {
            (with_frame_clock(Clone::clone), duration.raw_value())
        } else {
            (
                with_millis_clock(Clone::clone),
                duration.as_milliseconds_f64(),
            )
        };
        let source = self.clone();
        let mut inputs = vec![self.untyped()];
        if let Some(enabled) = &enabled {
            inputs.push(enabled.untyped());
        }
        let window = RefCell::new(Window::default());
        Self::computed_with_optional_inputs_and_cutoff(
            &inputs,
            [clock.untyped()],
            move |[tick]| {
                let target = source.get();
                let mut window = window.borrow_mut();
                if !target.is_finite()
                    || !span.is_finite()
                    || span <= 0.
                    || enabled.as_ref().is_some_and(|active| !active.get())
                    || window.base.is_none()
                {
                    tick(false);
                    window.reset(target);
                    return target;
                }
                if window.changes.is_empty() && window.base == Some(target) {
                    tick(false);
                    return target;
                }
                tick(true);
                let value = window.sample(clock.get(), target, span);
                if window.changes.is_empty() {
                    tick(false);
                }
                value
            },
            f64::eq,
            "smooth",
        )
    }
}

#[derive(Default)]
struct Window {
    base: Option<f64>,
    // One sample per distinct input time inside the active window. Store
    // absolute values so a repeated timestamp can replace a sample exactly.
    changes: VecDeque<(u64, f64)>,
}

impl Window {
    fn reset(&mut self, target: f64) {
        self.base = target.is_finite().then_some(target);
        self.changes.clear();
    }

    fn sample(&mut self, now: u64, target: f64, span: f64) -> f64 {
        if self.changes.back().is_some_and(|&(at, _)| now < at) {
            self.reset(target);
            return target;
        }
        while self
            .changes
            .front()
            .is_some_and(|&(at, _)| (now - at) as f64 >= span)
        {
            self.base = self.changes.pop_front().map(|(_, value)| value);
        }
        if self.changes.back().is_some_and(|&(at, _)| at == now) {
            self.changes.pop_back();
        }
        let start = self.base.unwrap();
        if self.changes.back().map_or(start, |&(_, value)| value) != target {
            self.changes.push_back((now, target));
        }
        // Each step has zero slope at both ends. Superposing the steps keeps
        // velocity continuous on a reversal, without restarting an ease on
        // every frame. The mean delay at constant speed is one third of span.
        // Weight absolute samples rather than subtracting two potentially
        // opposite extremes. A finite input step can overflow as a delta.
        let mut previous = start;
        let mut assigned = 0.;
        let mut result = 0.;
        for &(at, next) in &self.changes {
            let t = (now - at) as f64 / span;
            let weight = (1. - t).powi(4) * (1. + 4. * t);
            result += previous * (weight - assigned);
            previous = next;
            assigned = weight;
        }
        result + previous * (1. - assigned)
    }
}
