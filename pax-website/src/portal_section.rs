use crate::{
    site_theme::ReducedMotion,
    steerable_section::{ease, Prompt, TRAVEL_MS},
    PromptBubble, SelectionBox, SiteTheme, WaveAction,
};
use crate::portal_comet::PortalComet;
use glass_bricks::{GlassBricks, RoamingLight};
use pax_kit::*;
use std::f64::consts::TAU;

#[path = "portal_letters.rs"]
mod letters;

const NEON: Prompt = Prompt("Turn it neon");
const GLASS: Prompt = Prompt("Add some glass bricks and lights.");
const ENGAGE: Prompt = Prompt("Encourage engagement");
const TITLE: &str = "Coming soon: Pax Portal";
const BODY: &str =
    "A visual, promptable, designable workspace to turn your imagination into pixels.";
const LABEL: &str = "GET NOTIFIED";
const TITLE_MS: f64 = 1680.0;
const IGNITION_MS: f64 = 1550.0;
const BODY_MS: f64 = 1860.0;
const DRAW_MS: f64 = 620.0;
const LABEL_MS: f64 = 950.0;
const GLASS_MS: f64 = 1150.0;
const LIGHT_RADIUS: f64 = 0.89;
const ACCENT_MS: f64 = 2550.0;

#[pax]
#[has_helpers]
#[file("portal_section.pax")]
pub struct PortalSection {
    pub gpu: Property<bool>,
    pub light_mode: Property<bool>,
    pub paused: Property<bool>,
    pub reduced_motion: Property<bool>,
    pub stack_height: Property<f64>,
    pub narrow: Property<bool>,
    pub sign_width: Property<f64>,
    pub sign_height: Property<f64>,
    pub field_width: Property<f64>,
    pub field_x: Property<f64>,
    pub field_y: Property<f64>,
    pub message: Property<String>,
    pub send_time: Property<f64>,
    pub bubble_width: Property<f64>,
    pub bubble_opacity: Property<f64>,
    pub field_opacity: Property<f64>,
    pub draft: Property<String>,
    pub typing_title: Property<bool>,
    pub typing_body: Property<bool>,
    pub body_ready: Property<bool>,
    pub body_probe: Property<String>,
    pub body_text: Property<String>,
    pub body_width: Property<f64>,
    pub column_width: Property<f64>,
    pub button_draw: Property<f64>,
    pub typing_label: Property<bool>,
    pub button_ready: Property<bool>,
    pub selecting_wall: Property<bool>,
    pub glass: Property<f64>,
    pub wall_visible: Property<bool>,
    pub colors: Property<Vec<Color>>,
    pub lights: Property<Vec<RoamingLight>>,
    pub selecting_title: Property<bool>,
    pub selection_width: Property<f64>,
    pub selection_height: Property<f64>,
    pub selecting_button: Property<bool>,
    pub lead: Property<Vec<PathElement>>,
    pub script: Property<Vec<PathElement>>,
    pub underline: Property<Vec<PathElement>>,
    pub lit: Property<bool>,
    pub coral: Property<f64>,
    pub pink: Property<f64>,
    pub trace: Property<f64>,
    pub accent: Property<usize>,
    pub reveal: Property<f64>,
    pub gaze: Property<f64>,
    pub blink: Property<f64>,
    pub swing: Property<f64>,
    pub orbit: Property<f64>,
    #[pax(rust)]
    visible: bool,
    #[pax(rust)]
    measured: bool,
    #[pax(rust)]
    last: f64,
    #[pax(rust)]
    elapsed: f64,
}

impl PortalSection {
    pub fn mount(&mut self, ctx: &NodeContext) {
        if let Ok(reduced) = ctx.with_store(|motion: &mut ReducedMotion| motion.0.clone()) {
            let deps = [reduced.untyped()];
            self.reduced_motion
                .replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
        self.colors.set(vec![
            Color::rgb(0.into(), 225.into(), 255.into()),
            Color::rgb(255.into(), 7.into(), 116.into()),
            Color::rgb(255.into(), 162.into(), 6.into()),
        ]);
        self.lights
            .set(RoamingLight::initial_trio(&mut rand::thread_rng()));
        self.lead.set(letters::coming_soon());
        self.script.set(letters::portal());
        self.underline.set(letters::underline());
    }

    pub fn visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        // Leave the last pose under the nav without running the whole light show.
        self.visible =
            crate::reading_area::ReadingArea::from_context(ctx).intersects(event.current);
    }

    // The glass extends beyond the text that controls the animation clock.
    pub fn wall_visibility(&mut self, _: &NodeContext, event: Event<ViewportProximityChange>) {
        self.wall_visible.set_if_neq(event.current.is_in_viewport());
    }

    fn layout(&self, width: f64, at_button: bool, engage: f64) {
        let narrow = width < 520.0;
        let beside = width >= 896.0;
        let sign = width.min(if narrow { 342.0 } else { 600.0 });
        let height = sign * if narrow { 0.5 } else { 1.0 / 6.0 };
        self.narrow.set_if_neq(narrow);
        self.column_width.set_if_neq(width);
        self.sign_width.set_if_neq(sign);
        self.sign_height.set_if_neq(height);

        // The long glass command sits to the left of the button, then travels
        // across to its right. On phones the same movement stays below the CTA.
        let bottom = self.stack_height.get();
        let field = width.min(288.0);
        let (x, y, w) = if at_button {
            let travel = if self.gpu.get() {
                ease(engage / TRAVEL_MS)
            } else {
                1.0
            };
            let start = width.min(380.0);
            let (left, right, y) = if beside {
                (
                    (width * 0.5 - start - 126.0).min(0.0),
                    width * 0.5 + 136.0,
                    bottom - 21.0,
                )
            } else {
                (0.0, width - field, bottom + 90.0)
            };
            (
                left + (right - left) * travel,
                y,
                start + (field - start) * travel,
            )
        } else if beside {
            // Leave room for the short neon command beside the centered sign.
            ((width + sign) * 0.5 + 26.0, height * 0.55, 248.0)
        } else {
            ((width - field) * 0.5, -64.0, field)
        };
        self.field_width.set_if_neq(w);
        self.field_x.set_if_neq(x);
        self.field_y.set_if_neq(y);
    }

    pub fn measure_body(&mut self, ctx: &NodeContext) {
        let measured = ctx.measured_size.clone();
        let probe = self.body_probe.local();
        let text = self.body_text.local();
        let width = self.body_width.local();
        ctx.subscribe(&[measured.untyped()], move || {
            if let Some((advance, _)) = measured.get() {
                if advance > 0.0 {
                    width.set_if_neq(advance.ceil());
                    text.set_if_neq(probe.get());
                }
            }
        });
    }

    pub fn update(&mut self, ctx: &NodeContext) {
        if !self.measured {
            self.measured = crate::section_layout::bind_height_with_padding(
                ctx,
                "portal_stack",
                &self.stack_height,
                &Property::new(0.0),
            );
        }
        let now = ctx.elapsed_time_millis() as f64;
        let dt = (now - self.last).clamp(0.0, 150.0);
        self.last = now;
        let still = self.still();
        let moving = self.visible && !self.paused.get() && !still;
        if moving {
            self.elapsed += dt;
        }
        self.sample(ctx.bounds_self.get().0, self.elapsed, still);
        let width = ctx.viewport.get().width;
        if moving && self.glass.get() > 0.0 && width > 0.0 {
            let mut rng = rand::thread_rng();
            self.lights.update(|lights| {
                for light in lights {
                    light.advance(dt / 1000.0, width, LIGHT_RADIUS, &mut rng);
                }
            });
        }
    }

    fn still(&self) -> bool {
        self.reduced_motion.get() || !self.gpu.get()
    }

    fn sample(&self, width: f64, elapsed: f64, still: bool) {
        // Build the scene once. Only the decorations loop, so the button
        // never disappears under a pointer or loses keyboard focus mid-cycle.
        let time = if still { f64::INFINITY } else { elapsed };
        let neon = time - TITLE_MS;
        let on = neon - NEON.apply_ms();
        let body = on - IGNITION_MS;
        let draw = body - BODY_MS;
        let label = draw - DRAW_MS;
        let wall = label - LABEL_MS;
        let glass = wall - GLASS.apply_ms();
        // Skip the shader command entirely on software renderers.
        let gpu = self.gpu.get();
        let engage = if gpu { glass - GLASS_MS } else { wall };
        let accents = engage - ENGAGE.apply_ms();
        self.layout(width, wall >= 0.0, engage);
        self.typing_title.set_if_neq(neon < 0.0);
        self.typing_body.set_if_neq(body >= 0.0 && draw < 0.0);
        self.body_ready.set_if_neq(draw >= 0.0);
        self.button_draw.set_if_neq(ease(draw / (DRAW_MS - 100.0)));
        self.typing_label.set_if_neq(label >= 0.0 && wall < 0.0);
        self.button_ready.set_if_neq(wall >= 0.0);
        if neon < 0.0 {
            self.type_into(TITLE, time, TITLE_MS);
        } else if self.typing_body.get() {
            self.type_into(BODY, body, BODY_MS);
            // Replacing a native run invalidates its pending measurement. Keep
            // one prefix in flight, then catch up to the current keystroke.
            if self.body_probe.get() == self.body_text.get() {
                self.body_probe
                    .set_if_neq(self.draft.get().trim_end().to_owned());
            }
        } else if self.typing_label.get() {
            self.type_into(LABEL, label, LABEL_MS);
        }

        self.selecting_title.set_if_neq(neon >= 0.0 && on < 260.0);
        self.selecting_wall
            .set_if_neq(gpu && wall >= 0.0 && glass < 330.0);
        self.selecting_button
            .set_if_neq((draw >= 0.0 && label < 0.0) || (engage >= 0.0 && accents < 0.0));
        self.glass
            .set_if_neq(if gpu { ease(glass / 860.0) } else { 0.0 });

        // Fade the empty composer along with its last sent message.
        self.bubble_opacity.set_if_neq(if engage < 0.0 {
            ease(-engage / 220.0)
        } else {
            1.0
        });
        let opacity = if neon >= 0.0 && body < 0.0 {
            self.prompt(&NEON, neon, 143.0);
            ease(neon / 170.0) * ease(-body / 300.0)
        } else if wall >= 0.0 && engage < 0.0 {
            self.prompt(&GLASS, wall, 334.0);
            ease(wall / 170.0)
        } else if engage >= 0.0 && accents < 1750.0 {
            self.prompt(&ENGAGE, engage, 246.0);
            ease(wall / 170.0) * ease((1750.0 - accents) / 460.0)
        } else {
            0.0
        };
        self.field_opacity.set_if_neq(opacity);

        // Fit the original type first. Open the handles to the full sign as it lights.
        let expand = ease((on + 160.0) / 160.0);
        let width = self.sign_width.get();
        let (text_w, text_h) = if self.narrow.get() {
            (240.0, 92.0)
        } else {
            (width * 0.96, width * 0.11)
        };
        self.selection_width
            .set_if_neq(text_w + (width - text_w) * expand);
        self.selection_height
            .set_if_neq(text_h + (self.sign_height.get() - text_h) * expand);
        self.lit.set_if_neq(gpu && on >= 0.0);
        self.coral.set_if_neq(ignite(on));
        self.pink.set_if_neq(ignite(on - 215.0));
        self.trace.set_if_neq(ease((on - 510.0) / 650.0));
        self.perform(if still { -1.0 } else { accents });
    }

    fn type_into(&self, text: &str, time: f64, duration: f64) {
        // Briefly show the empty handles before the first keystroke.
        let progress = ((time - 190.0) / (duration - 350.0)).clamp(0.0, 1.0);
        let count = (progress * text.chars().count() as f64).ceil() as usize;
        let mut typed: String = text.chars().take(count).collect();
        if text == TITLE && self.narrow.get() {
            typed = typed.replace(": ", ":\n");
        }
        self.draft.set_if_neq(typed);
    }

    fn prompt(&self, prompt: &Prompt, time: f64, width: f64) {
        prompt.compose(time, &self.message, &self.send_time);
        self.bubble_width.set_if_neq(width);
    }

    fn perform(&self, ms: f64) {
        if ms < 0.0 {
            self.accent.set_if_neq(0);
            return;
        }
        let accent = 1 + (ms / ACCENT_MS) as usize % 3;
        let local = ms % ACCENT_MS;
        let t = local / ACCENT_MS;
        self.accent.set_if_neq(accent);
        self.reveal
            .set_if_neq(ease(local.min(ACCENT_MS - local) / 360.0));
        match accent {
            1 => {
                self.gaze.set_if_neq(
                    -3.5 + 7.0 * ease((t - 0.25) / 0.12) - 3.5 * ease((t - 0.66) / 0.09),
                );
                self.blink
                    .set_if_neq(0.08 + 0.92 * ease((local - 1380.0).abs() / 95.0));
            }
            2 => {
                let strike = (t * 2.0).fract();
                self.swing
                    .set_if_neq(34.0 * (strike * TAU * 3.0).sin() * (1.0 - strike).powi(2));
            }
            _ => {
                self.orbit.set_if_neq(t * TAU * 2.0);
            }
        }
    }
}

// Two brief partial dips while each run warms up. Once lit the tubes hold steady.
fn ignite(ms: f64) -> f64 {
    match ms {
        t if t < 0.0 => 0.07,
        t if t < 85.0 => 0.58,
        t if t < 165.0 => 0.21,
        t if t < 230.0 => 0.83,
        t if t < 275.0 => 0.52,
        _ => 1.0,
    }
}

#[helpers]
impl PortalSection {
    pub fn row_sizes(sign_height: f64) -> Vec<Option<Size>> {
        vec![
            Some(Size::Pixels(sign_height.into())),
            None,
            // Bottom-align the pill to add 8px of space above it for the accents.
            Some(Size::Pixels((50.6 + 8.0).into())),
        ]
    }

    pub fn orbit_x(angle: f64) -> f64 {
        112.0 * angle.cos()
    }
    pub fn orbit_y(angle: f64) -> f64 {
        44.0 * angle.sin() - 19.0 * angle.cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_visible_wall_can_hold_the_last_pose_above_the_aquarium() {
        use crate::scroll_story::{proximity_at, with_scroll_context};
        with_scroll_context(|ctx, _| {
            let mut portal = PortalSection::default();
            portal.wall_visibility(ctx, proximity_at(-512., 600.));
            portal.visibility(ctx, proximity_at(-450., 476.));
            assert!(portal.wall_visible.get());
            assert!(!portal.visible);
            portal.visibility(ctx, proximity_at(-250., 476.));
            assert!(portal.visible);
        });
    }

    #[test]
    fn entrance_builds_the_portal_once_before_looping_the_accents() {
        let section = PortalSection::default();
        section.gpu.set(true);
        let sample = |ms| section.sample(342.0, ms, false);
        sample(0.0);
        assert!(section.typing_title.get() && section.draft.get().is_empty());
        assert_eq!(section.field_opacity.get(), 0.0);
        assert!(!section.body_ready.get() && !section.button_ready.get());
        sample(TITLE_MS - 100.0);
        assert_eq!(section.draft.get(), "Coming soon:\nPax Portal");
        let body = TITLE_MS + NEON.apply_ms() + IGNITION_MS;
        sample(body + 50.0);
        assert!(section.lit.get() && section.typing_body.get() && section.draft.get().is_empty());
        sample(body + BODY_MS - 50.0);
        assert_eq!(section.draft.get(), BODY);
        assert!(!section.body_ready.get());
        assert_eq!(section.button_draw.get(), 0.0);
        let draw = body + BODY_MS;
        sample(draw);
        assert!(section.body_ready.get() && section.selecting_button.get());
        assert_eq!(section.button_draw.get(), 0.0);
        assert!(!section.button_ready.get());
        let label = draw + DRAW_MS;
        sample(label - 300.0);
        assert!(section.body_ready.get() && !section.button_ready.get());
        assert!(section.selecting_button.get());
        assert!(section.button_draw.get() > 0.0 && section.button_draw.get() < 1.0);
        sample(label + 50.0);
        assert!(section.typing_label.get() && section.draft.get().is_empty());
        let glass = label + LABEL_MS + GLASS.apply_ms();
        sample(glass - 100.0);
        assert!(section.button_ready.get() && section.selecting_wall.get());
        assert_eq!(section.message.get(), GLASS.0);
        assert_eq!(section.glass.get(), 0.0);
        let accents = glass + GLASS_MS + ENGAGE.apply_ms();
        sample(accents - 60.0);
        assert!(section.selecting_button.get() && section.glass.get() == 1.0);
        assert_eq!(section.message.get(), ENGAGE.0);
        for offset in [0.0, 3.0 * ACCENT_MS, 6.0 * ACCENT_MS] {
            sample(accents + offset + 2000.0);
            assert_eq!(section.field_opacity.get(), 0.0);
            assert!(section.lit.get() && section.body_ready.get() && section.button_ready.get());
            assert_eq!(section.accent.get(), 1);
        }
    }

    #[test]
    fn a_typing_frame_does_not_invalidate_the_pending_measurement() {
        let section = PortalSection::default();
        let body = TITLE_MS + NEON.apply_ms() + IGNITION_MS;
        section.sample(950.0, body + 310.0, false);
        let pending = section.body_probe.get();
        assert!(!pending.is_empty());
        section.sample(950.0, body + 510.0, false);
        assert_eq!(section.body_probe.get(), pending);
        section.body_text.set(pending.clone());
        section.sample(950.0, body + 560.0, false);
        assert!(section.body_probe.get().len() > pending.len());
        assert_eq!(section.body_probe.get(), section.draft.get().trim_end());
    }

    #[test]
    fn reduced_motion_skips_directly_to_the_lit_scene() {
        let section = PortalSection::default();
        section.gpu.set(true);
        section.sample(948.0, 0.0, true);
        assert!(section.lit.get() && section.body_ready.get() && section.button_ready.get());
        assert_eq!(section.glass.get(), 1.0);
        assert_eq!(section.field_opacity.get(), 0.0);
        assert_eq!(section.accent.get(), 0);
    }

    #[test]
    fn software_rendering_starts_with_readable_copy_and_a_usable_button() {
        let section = PortalSection::default();
        section.sample(342.0, 0.0, section.still());
        assert!(!section.lit.get() && !section.typing_title.get());
        assert!(section.button_ready.get() && section.body_ready.get());
        assert_eq!(section.field_opacity.get(), 0.0);
        assert_eq!(section.accent.get(), 0);
        assert_eq!(section.glass.get(), 0.0);
    }

    #[test]
    fn each_accent_leaves_before_the_next_arrives() {
        let section = PortalSection::default();
        for i in 0..3 {
            let start = i as f64 * ACCENT_MS;
            section.perform(start);
            assert_eq!(section.accent.get(), i + 1);
            assert_eq!(section.reveal.get(), 0.0);
            section.perform(start + ACCENT_MS / 2.0);
            assert_eq!(section.reveal.get(), 1.0);
        }
        section.perform(-1.0);
        assert_eq!(section.accent.get(), 0);
    }

    #[test]
    fn both_tubes_are_steady_before_the_next_prompt() {
        assert_eq!(ignite(IGNITION_MS - 215.0), 1.0);
        assert_eq!(ignite(IGNITION_MS), 1.0);
    }
}
