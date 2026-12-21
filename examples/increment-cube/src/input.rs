use pax_kit::*;

/// Squeeze the artwork on press and emit one `@submit` on a valid release.
#[pax]
#[file("input.pax")]
pub struct Pressable {
    pub pulse: Property<f64>,
    #[pax(rust)]
    pub poke: Poke,
}

impl Pressable {
    pub fn mount(&mut self, _: &NodeContext) {
        self.pulse.set(1.0);
    }

    pub fn hover(&mut self, ctx: &NodeContext, _: Event<MouseOver>) {
        ctx.set_cursor(cursor::CursorStyle::Pointer);
    }

    pub fn leave(&mut self, ctx: &NodeContext, _: Event<MouseOut>) {
        ctx.set_cursor(cursor::CursorStyle::Auto);
    }

    pub fn down(&mut self, _: &NodeContext, event: Event<MouseDown>) {
        if event.mouse.button == MouseButton::Left {
            self.press(None, event.mouse.x, event.mouse.y);
        }
    }

    pub fn mouse_move(&mut self, _: &NodeContext, event: Event<MouseMove>) {
        if self.poke.moved(None, event.mouse.x, event.mouse.y) {
            self.relax();
        }
    }

    pub fn up(&mut self, ctx: &NodeContext, event: Event<MouseUp>) {
        if event.mouse.button == MouseButton::Left {
            self.end_press(ctx, None, event.mouse.x, event.mouse.y);
        }
    }

    pub fn mouse_cancel(&mut self, _: &NodeContext, event: Event<MouseCancel>) {
        if event.mouse.button == MouseButton::Left && self.poke.cancel(None) {
            self.relax();
        }
    }

    pub fn touch_start(&mut self, _: &NodeContext, event: Event<TouchStart>) {
        if let Some(touch) = event.touches.first() {
            self.press(Some(touch.identifier), touch.x, touch.y);
        }
    }

    pub fn touch_move(&mut self, _: &NodeContext, event: Event<TouchMove>) {
        for touch in &event.touches {
            if self.poke.moved(Some(touch.identifier), touch.x, touch.y) {
                self.relax();
            }
        }
    }

    pub fn touch_end(&mut self, ctx: &NodeContext, event: Event<TouchEnd>) {
        for touch in &event.touches {
            if self.end_press(ctx, Some(touch.identifier), touch.x, touch.y) {
                // A handled tap must not generate a second, compatibility mouse poke.
                event.prevent_default();
            }
        }
    }

    pub fn touch_cancel(&mut self, _: &NodeContext, event: Event<TouchCancel>) {
        for touch in &event.touches {
            if self.poke.cancel(Some(touch.identifier)) {
                self.relax();
            }
        }
    }

    fn press(&mut self, id: Option<i64>, x: f64, y: f64) {
        if self.poke.begin(id, x, y) {
            self.pulse.local().ease_to(
                0.88,
                Duration::Milliseconds(90.into()),
                EasingCurve::OutQuad,
            );
        }
    }

    fn end_press(&mut self, ctx: &NodeContext, id: Option<i64>, x: f64, y: f64) -> bool {
        if !self.poke.owns(id) {
            return false;
        }
        if !self.poke.end(id, x, y) {
            self.relax();
            return false;
        }
        self.pulse.local().ease_to(
            1.10,
            Duration::Milliseconds(130.into()),
            EasingCurve::OutQuad,
        );
        self.pulse.local().ease_to_later(
            1.0,
            Duration::Milliseconds(230.into()),
            EasingCurve::InOutQuad,
        );
        ctx.submit();
        true
    }

    fn relax(&mut self) {
        self.pulse.local().ease_to(
            1.0,
            Duration::Milliseconds(160.into()),
            EasingCurve::OutQuad,
        );
    }
}

/// A poke belongs to the cube pressed, even if a different face rotates under
/// the pointer before release. Moving more than 12px cancels activation.
#[derive(Clone, Debug, Default)]
pub struct Poke {
    active: Option<(Option<i64>, f64, f64)>,
}

impl Poke {
    pub fn owns(&self, id: Option<i64>) -> bool {
        self.active.is_some_and(|(active, _, _)| active == id)
    }

    pub fn begin(&mut self, id: Option<i64>, x: f64, y: f64) -> bool {
        if self.active.is_some() {
            return false;
        }
        self.active = Some((id, x, y));
        true
    }

    pub fn moved(&mut self, id: Option<i64>, x: f64, y: f64) -> bool {
        if let Some((active, start_x, start_y)) = self.active {
            if active == id && (x - start_x).hypot(y - start_y) > 12.0 {
                return self.cancel(id);
            }
        }
        false
    }

    pub fn end(&mut self, id: Option<i64>, x: f64, y: f64) -> bool {
        self.moved(id, x, y);
        self.cancel(id)
    }

    pub fn cancel(&mut self, id: Option<i64>) -> bool {
        if self.owns(id) {
            self.active = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poke_requires_a_matching_sequence_and_activates_once() {
        let mut poke = Poke::default();
        assert!(!poke.end(None, 10.0, 20.0));
        assert!(poke.begin(Some(7), 10.0, 20.0));
        assert!(!poke.begin(Some(8), 10.0, 20.0));
        assert!(!poke.end(Some(8), 10.0, 20.0));
        assert!(poke.end(Some(7), 12.0, 22.0));
        assert!(!poke.end(Some(7), 12.0, 22.0));
    }

    #[test]
    fn drag_and_cancellation_never_activate_even_after_returning_to_origin() {
        let mut poke = Poke::default();
        poke.begin(None, 10.0, 20.0);
        assert!(poke.moved(None, 100.0, 20.0));
        assert!(!poke.end(None, 10.0, 20.0));
        poke.begin(None, 10.0, 20.0);
        assert!(!poke.end(None, 100.0, 20.0));
        poke.begin(None, 10.0, 20.0);
        assert!(poke.cancel(None));
        assert!(!poke.end(None, 10.0, 20.0));
    }
}
