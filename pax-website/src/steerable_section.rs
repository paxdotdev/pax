use crate::{site_theme::ReducedMotion, GetStarted, HeroCluster, NativePigment, SiteTheme};
use pax_kit::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Edit {
    Type,
    Grow,
    Pigment,
    Skin,
    Foil,
    Subtitle,
    Depth,
    Picker,
    Reset,
}

const EDITS: [Edit; 8] = [
    Edit::Grow,
    Edit::Pigment,
    Edit::Skin,
    Edit::Foil,
    Edit::Subtitle,
    Edit::Depth,
    Edit::Picker,
    Edit::Reset,
];
const TYPE_MS: f64 = 2350.0;
const TITLE_SCALE: f64 = 1.15;
const TITLE_GROWTH: f64 = 0.32;
pub(crate) const TRAVEL_MS: f64 = 420.0;
const READ_MS: f64 = 170.0;
const SEND_MS: f64 = 420.0;

pub(crate) struct Prompt(pub &'static str);

impl Prompt {
    fn typing_ms(&self) -> f64 {
        // Keep short commands legible and let longer commands type faster.
        230.0 + 26.0 * self.0.chars().count() as f64
    }

    fn send_ms(&self) -> f64 {
        TRAVEL_MS + self.typing_ms() + READ_MS
    }

    pub(crate) fn apply_ms(&self) -> f64 {
        self.send_ms() + SEND_MS
    }

    pub(crate) fn compose(
        &self,
        within: f64,
        message: &Property<String>,
        send_time: &Property<f64>,
    ) {
        let progress = ((within - TRAVEL_MS) / self.typing_ms()).clamp(0.0, 1.0);
        let count = (progress * self.0.chars().count() as f64).ceil() as usize;
        let end = self
            .0
            .char_indices()
            .nth(count)
            .map_or(self.0.len(), |(i, _)| i);
        let typed = &self.0[..end];
        if message.get() != typed {
            message.set(typed.to_owned());
        }
        send_time.set_if_neq((within - self.send_ms()).clamp(-1.0, SEND_MS));
    }
}

impl Edit {
    fn duration(self) -> f64 {
        match self {
            Self::Type => TYPE_MS,
            Self::Picker => self.apply_ms() + 4200.0,
            _ => self.apply_ms() + 1800.0,
        }
    }

    fn apply_ms(self) -> f64 {
        Prompt(self.prompt()).apply_ms()
    }

    fn destination(self) -> Option<&'static str> {
        match self {
            Self::Skin => Some("#skin_composer"),
            Self::Subtitle => Some("#subtitle_composer"),
            Self::Picker => Some("#picker_composer"),
            _ => None,
        }
    }

    // Manrope SemiBold advances at 18.2px, plus the two bubble insets.
    fn bubble_width(self) -> f64 {
        match self {
            Self::Type => 0.0,
            Self::Grow => 92.0,
            Self::Pigment => 152.0,
            Self::Skin => 427.0,
            Self::Foil => 172.0,
            Self::Subtitle => 293.0,
            Self::Depth => 126.0,
            Self::Picker => 337.0,
            Self::Reset => 204.0,
        }
    }

    fn at(elapsed: f64, gpu: bool) -> (Self, f64) {
        if elapsed < TYPE_MS {
            return (Self::Type, elapsed);
        }
        let edits = EDITS.into_iter().filter(|edit| gpu || *edit != Self::Depth);
        let period = edits.clone().map(Self::duration).sum::<f64>();
        let mut within = (elapsed - TYPE_MS) % period;
        for edit in edits {
            if within < edit.duration() {
                return (edit, within);
            }
            within -= edit.duration();
        }
        (Self::Grow, 0.0)
    }

    fn prompt(self) -> &'static str {
        match self {
            Self::Type => "",
            Self::Grow => "Bigger.",
            Self::Pigment => "More colorful.",
            Self::Skin => "Turn the background into animated snakeskin",
            Self::Foil => "Make it gold foil.",
            Self::Subtitle => "Add a subheading in Japanese",
            Self::Depth => "Make it 3D.",
            Self::Picker => "Add a color picker for the snakeskin",
            Self::Reset => "Back to the original.",
        }
    }
}

pub(crate) fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[pax]
#[has_helpers]
#[file("steerable_section.pax")]
pub struct SteerableSection {
    pub light_mode: Property<bool>,
    pub reduced_motion: Property<bool>,
    pub gpu: Property<bool>,
    pub tint: Property<Color>,
    pub skin_visible: Property<bool>,
    pub section_width: Property<f64>,
    pub content_height: Property<f64>,
    pub prompt_height: Property<f64>,
    pub _height_bound: Property<bool>,
    pub skin: Property<bool>,
    pub subtitle: Property<bool>,
    pub picker: Property<bool>,
    pub picker_open: Property<bool>,
    pub title_width: Property<f64>,
    pub title_height: Property<f64>,
    pub grown_width: Property<f64>,
    pub grown_height: Property<f64>,
    pub title_selected: Property<bool>,
    pub canvas_selected: Property<bool>,
    pub subtitle_selected: Property<bool>,
    pub picker_selected: Property<bool>,
    pub message: Property<String>,
    pub send_time: Property<f64>,
    pub bubble_width: Property<f64>,
    pub bubble_opacity: Property<f64>,
    pub panel_opacity: Property<f64>,
    #[pax(rust)]
    destination: Option<&'static str>,
    pub count: Property<usize>,
    pub mode: Property<usize>,
    pub enlargement: Property<f64>,
    pub cursor: Property<bool>,
    pub material_time: Property<f64>,
    pub sweep: Property<f64>,
    #[pax(rust)]
    visible: bool,
    #[pax(rust)]
    elapsed: f64,
    #[pax(rust)]
    last: f64,
}

#[helpers]
impl SteerableSection {
    pub fn row_sizes(grown_height: f64, compact: bool) -> Vec<Option<Size>> {
        let composer = if compact { 116.0 } else { 0.0 };
        vec![Some(Size::Pixels((composer + 8.0 + grown_height).into()))]
    }

    pub fn composer_width(width: f64, ideal: f64) -> f64 {
        let column = if width < 760.0 {
            width - 48.0
        } else {
            width * 0.88
        };
        let left = if width < 760.0 { 0.0 } else { 372.0 };
        ideal.min(column - left - 8.0).max(0.0)
    }
}

impl SteerableSection {
    pub fn mount(&mut self, ctx: &NodeContext) {
        if let Ok(reduced) = ctx.with_store(|motion: &mut ReducedMotion| motion.0.clone()) {
            let deps = [reduced.untyped()];
            self.reduced_motion
                .replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
        let bounds = ctx.bounds_self.clone();
        let deps = [bounds.untyped()];
        self.section_width
            .replace_with(LocalProperty::computed(move || bounds.get().0, &deps));
        self.restore_tint();
    }

    fn restore_tint(&self) {
        // Match the near-black base of the original Snakeskin material.
        self.tint.set(Color::from_hex("101012"));
    }

    pub fn visibility(&mut self, _: &NodeContext, event: Event<ViewportProximityChange>) {
        self.visible = event.current.is_in_viewport();
    }

    fn move_composer(
        &mut self,
        ctx: &NodeContext,
        edit: Edit,
        still: bool,
    ) -> Result<(), NodeError> {
        let target = edit.destination();
        if self.destination == target {
            return Ok(());
        }
        let root = ctx.app_root()?;
        let panel = root.query("#steerable_composer").one()?;
        let travel = panel.animated(
            Duration::Milliseconds(TRAVEL_MS.into()),
            EasingCurve::InOutQuad,
        );
        match target {
            Some(id) => {
                let host = root.query(id).one()?;
                if still {
                    panel.move_to_append_child(&host)?;
                } else {
                    travel.move_to_append_child(&host)?;
                }
            }
            None => travel.move_to_home()?,
        }
        self.destination = target;
        Ok(())
    }

    fn compose(&mut self, ctx: &NodeContext, edit: Edit, within: f64, still: bool) {
        // Hosts can still be mounting on the first frame of reduced motion.
        if self.move_composer(ctx, edit, still).is_err() || edit == Edit::Type {
            self.panel_opacity.set_if_neq(0.0);
            return;
        }
        self.panel_opacity.set_if_neq(if still {
            1.0
        } else {
            ease((self.elapsed - TYPE_MS) / 240.0)
        });
        Prompt(edit.prompt()).compose(within, &self.message, &self.send_time);
        self.bubble_width.set_if_neq(edit.bubble_width());
        self.bubble_opacity
            .set_if_neq(ease((edit.duration() - within) / 190.0));
    }

    pub fn update(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            // Keep View Source clear at the top. Match the starter’s 68px gutter at the bottom.
            self._height_bound
                .set(crate::section_layout::bind_height_with_padding(
                    ctx,
                    "steerable_content",
                    &self.content_height,
                    &Property::new(crate::section_layout::SECTION_EDGE_PX + 68.0),
                ));
        }
        let now = ctx.elapsed_time_millis() as f64;
        let dt = (now - self.last).clamp(0.0, 150.0);
        self.last = now;
        let still = self.reduced_motion.get();
        if self.visible && !still && !self.picker_open.get() {
            self.elapsed += dt;
        }
        let gpu = self.gpu.get();
        let (edit, within) = if still {
            (Edit::Picker, Edit::Picker.apply_ms() + 800.0)
        } else {
            Edit::at(self.elapsed, gpu)
        };
        let apply_ms = edit.apply_ms();
        let applied = within >= apply_ms;
        let reset = edit == Edit::Reset && applied;
        let has = |target| !reset && (edit > target || (edit == target && applied));
        let title = matches!(
            edit,
            Edit::Type | Edit::Grow | Edit::Pigment | Edit::Foil | Edit::Depth
        );
        let canvas = matches!(edit, Edit::Skin | Edit::Reset)
            || (matches!(edit, Edit::Subtitle | Edit::Picker) && !applied);
        self.title_selected.set_if_neq(title);
        self.canvas_selected.set_if_neq(canvas);
        self.subtitle_selected
            .set_if_neq(edit == Edit::Subtitle && applied);
        self.picker_selected
            .set_if_neq(edit == Edit::Picker && applied);
        self.compose(ctx, edit, within, still);

        if reset && self.skin.get() {
            self.restore_tint();
        }
        self.skin.set_if_neq(has(Edit::Skin));
        self.subtitle.set_if_neq(has(Edit::Subtitle));
        self.picker.set_if_neq(has(Edit::Picker));
        let count = if edit == Edit::Type {
            (((within - 350.0).max(0.0) / 58.0) as usize).min("Exquisitely steerable".len())
        } else {
            "Exquisitely steerable".len()
        };
        self.count.set_if_neq(count);
        self.cursor.set_if_neq(edit == Edit::Type);
        let change = ease((within - apply_ms) / 400.0);
        self.enlargement.set_if_neq(match edit {
            Edit::Type => 0.0,
            Edit::Grow => TITLE_GROWTH * change,
            Edit::Reset => TITLE_GROWTH * (1.0 - change),
            _ => TITLE_GROWTH,
        });
        let mode = if gpu && !still && has(Edit::Depth) {
            4
        } else if has(Edit::Foil) {
            3
        } else if has(Edit::Pigment) {
            2
        } else {
            0
        };
        self.mode.set_if_neq(mode);
        self.material_time
            .set_if_neq(if !still && matches!(mode, 2 | 4) {
                self.elapsed / 1000.0
            } else {
                0.0
            });
        self.sweep.set_if_neq(if edit == Edit::Foil {
            ease((within - apply_ms) / 1480.0)
        } else if still {
            0.62
        } else {
            1.0
        });
    }
}

#[pax]
#[file("selection_box.pax")]
pub struct SelectionBox {}

#[pax]
#[file("prompt_bubble.pax")]
pub struct PromptBubble {
    pub message: Property<String>,
    pub light_mode: Property<bool>,
    pub still: Property<bool>,
    pub send_time: Property<f64>,
    pub bubble_width: Property<f64>,
    pub bubble_opacity: Property<f64>,
    pub width_px: Property<f64>,
    pub shrink: Property<f64>,
    pub lift: Property<f64>,
    pub extra_height: Property<f64>,
    pub text_width: Property<f64>,
    pub display_text: Property<String>,
    pub small: Property<bool>,
}

impl PromptBubble {
    pub fn measure_command(&mut self, ctx: &NodeContext) {
        let measured = ctx.measured_size.clone();
        let small = self.small.local();
        let deps = [measured.untyped(), small.untyped()];
        self.extra_height.replace_with(LocalProperty::computed(
            move || {
                // The 44px field already accommodates the first line of Manrope.
                let line = if small.get() { 22.0 } else { 26.0 };
                measured
                    .get()
                    .map_or(0.0, |(_, h)| (h.ceil() - line).max(0.0))
            },
            &deps,
        ));
    }

    pub fn sample(&mut self, ctx: &NodeContext) {
        let width = ctx.bounds_self.get().0;
        self.small
            .set_if_neq(width < 282.0 && self.bubble_width.get() > 244.0);
        let ms = self.send_time.get();
        // Pull the leading edge in first, then spring upward off the cleared field.
        let shrink = ease(ms / 195.0);
        self.shrink.set_if_neq(shrink);
        // Keep the caret's space reserved as the send arrow disappears. The
        // same column then fits the same words all the way through the lift.
        let mut text = self.message.get();
        if ms < 0.0 && !text.is_empty() {
            text.push_str("\u{2060}|"); // Keep the caret attached to the last letter.
        }
        self.display_text.set_if_neq(text);
        let (bubble, column) = command_widths(width, self.bubble_width.get(), shrink, ms >= 0.0);
        self.width_px.set_if_neq(bubble);
        self.text_width.set_if_neq(column);
        self.lift.set_if_neq(
            ease((ms - 55.0) / 220.0) * 1.07 - ease((ms - 275.0) / (SEND_MS - 275.0)) * 0.07,
        );
    }
}

fn command_widths(field: f64, ideal: f64, shrink: f64, sent: bool) -> (f64, f64) {
    const INSET: f64 = 14.0;
    const ARROW: f64 = 42.0;
    const CARET: f64 = 6.0;
    let draft = field - INSET - ARROW;
    let target = ideal.min(draft - CARET + 2.0 * INSET);
    let bubble = field + (target - field) * shrink;
    let column = if sent {
        (draft - CARET).min(bubble - 2.0 * INSET)
    } else {
        draft
    };
    (bubble.max(1.0), column.max(1.0))
}

#[pax]
#[has_helpers]
#[file("steerable_title.pax")]
pub struct SteerableTitle {
    pub light_mode: Property<bool>,
    pub compact: Property<bool>,
    pub selected: Property<bool>,
    pub enlargement: Property<f64>,
    pub clusters: Property<Vec<HeroCluster>>,
    pub count: Property<usize>,
    pub font_px: Property<f64>,
    pub text_x: Property<f64>,
    pub text_y: Property<f64>,
    pub tilt_x: Property<Rotation>,
    pub tilt_y: Property<Rotation>,
    pub face_transform: Property<Transform2D>,
    pub box_width: Property<f64>,
    pub box_height: Property<f64>,
    pub grown_width: Property<f64>,
    pub grown_height: Property<f64>,
    pub wrap_origin: Property<f64>,
    pub mode: Property<usize>,
    #[pax(rust)]
    advances: Vec<f64>,
    pub time: Property<f64>,
    pub sweep: Property<f64>,
    pub cursor: Property<bool>,
}

// Manrope's ascent and descent are 2132 and 600 units on a 2000-unit em.
const MANROPE_ASCENT: f64 = 2132.0 / 2000.0;
const MANROPE_LINE: f64 = (2132.0 + 600.0) / 2000.0;
const TITLE_LINE_BOX: f64 = 1.18;

impl SteerableTitle {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let run = crate::hero_outlines::steerable_run();
        let start = "Exquisitely ".len();
        self.wrap_origin.set(
            run.clusters
                .iter()
                .find(|c| c.byte_start == start)
                .unwrap()
                .x,
        );
        let tilt_x = 13_f64.to_radians();
        let tilt_y = -16_f64.to_radians();
        self.tilt_x.set(Rotation::Radians(tilt_x.into()));
        self.tilt_y.set(Rotation::Radians(tilt_y.into()));
        // Invert the XY projection of Ry * Rx on the front plane. At z=0 the
        // projected outline then matches the flat path at every point.
        self.face_transform.set(Transform2D {
            scale: Some([
                Size::Percent((100.0 / tilt_y.cos()).into()),
                Size::Percent((100.0 / tilt_x.cos()).into()),
            ]),
            skew: Some([
                Rotation::Radians((-tilt_y.sin() * tilt_x.tan()).into()),
                Rotation::default(),
            ]),
            ..Default::default()
        });
        self.advances = run.clusters.iter().map(|c| c.x + c.advance).collect();
        self.clusters.set(run.clusters);
        self.sample(ctx);
    }

    pub fn sample(&mut self, ctx: &NodeContext) {
        let compact = self.compact.get();
        let available = (ctx.bounds_self.get().0 - 20.0).max(1.0);
        let count = self.count.get();
        let ems = if compact {
            self.wrap_origin.get()
        } else {
            self.advances.last().copied().unwrap_or(1.0)
        };
        // Apply the display scale after fitting so it also reaches narrow columns.
        // Reserve space for the adjacent composer at full enlargement.
        let type_width = if compact {
            available
        } else {
            (available - 268.0).max(1.0)
        };
        let grown_font = ((if compact { 42.0_f64 } else { 58.0_f64 }) * (1.0 + TITLE_GROWTH))
            .min(type_width / ems)
            * TITLE_SCALE;
        let base_font = grown_font / (1.0 + TITLE_GROWTH);
        let font = base_font * (1.0 + self.enlargement.get());
        // Keep the copy fixed even before the second line has been typed.
        self.grown_height
            .set_if_neq((TITLE_LINE_BOX + if compact { MANROPE_LINE } else { 0.0 }) * grown_font);
        // The handles start 14px outside the column. Cancel the traced E's
        // 0.07em side bearing so its ink stays flush with the starter label.
        self.text_x.set_if_neq(14.0 - 0.07 * font);
        self.text_y
            .set_if_neq((Self::baseline(false) - 0.72) * (base_font - font));
        let width = self
            .advances
            .iter()
            .take(count)
            .enumerate()
            .filter(|(i, _)| *i != 11)
            .map(|(i, end)| {
                end - if compact && i >= 12 {
                    self.wrap_origin.get()
                } else {
                    0.0
                }
            })
            .fold(0.0, f64::max);
        self.font_px.set_if_neq(font);
        // Keep the same prompt measure during growth and reset so a sent
        // message does not change line breaks as it follows the title.
        self.grown_width.set_if_neq(18.0 + width * grown_font);
        self.box_width.set_if_neq(18.0 + width * font);
        self.box_height.set_if_neq(
            (TITLE_LINE_BOX
                + if compact && count > 12 {
                    MANROPE_LINE
                } else {
                    0.0
                })
                * font,
        );
    }
}

#[helpers]
impl SteerableTitle {
    pub fn baseline(second_line: bool) -> f64 {
        // The native selection run is vertically centered inside the outline box.
        (TITLE_LINE_BOX - MANROPE_LINE) * 0.5
            + MANROPE_ASCENT
            + if second_line { MANROPE_LINE } else { 0.0 }
    }

    pub fn depth(seconds: f64, ordinal: usize, font_px: f64) -> f64 {
        (0.16 + 0.13 * (seconds * 3.0 - ordinal as f64 * 0.52).sin()) * font_px
    }
}

#[cfg(test)]
mod prompt_tests {
    use super::command_widths;

    #[test]
    fn a_long_prompt_keeps_its_text_column_through_the_send() {
        for field in [250.0, 272.0, 320.0, 342.0] {
            let (_, draft) = command_widths(field, 334.0, 0.0, false);
            let (_, start) = command_widths(field, 334.0, 0.0, true);
            assert!(start < draft);
            for shrink in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let (width, column) = command_widths(field, 334.0, shrink, true);
                assert_eq!(column, start);
                assert!(column + 28.0 <= width && width <= field);
            }
        }
    }

    #[test]
    fn short_prompts_shrink_to_their_own_width() {
        assert_eq!(command_widths(244.0, 92.0, 1.0, true), (92.0, 64.0));
    }
}
