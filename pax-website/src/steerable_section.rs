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
const PROMPT_MS: f64 = 320.0;
const APPLY_MS: f64 = 980.0;

impl Edit {
    fn duration(self) -> f64 {
        match self {
            Self::Picker => 5200.0,
            Self::Type => TYPE_MS,
            _ => 2900.0,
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

fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[pax]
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
    pub title_selected: Property<bool>,
    pub canvas_selected: Property<bool>,
    pub subtitle_selected: Property<bool>,
    pub picker_selected: Property<bool>,
    pub title_prompt: Property<String>,
    pub background_prompt: Property<String>,
    pub subtitle_prompt: Property<String>,
    pub picker_prompt: Property<String>,
    pub count: Property<usize>,
    pub mode: Property<usize>,
    pub enlargement: Property<f64>,
    pub cursor: Property<bool>,
    pub roll: Property<f64>,
    pub material_time: Property<f64>,
    pub sweep: Property<f64>,
    #[pax(rust)]
    visible: bool,
    #[pax(rust)]
    elapsed: f64,
    #[pax(rust)]
    last: f64,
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

    pub fn update(&mut self, ctx: &NodeContext) {
        if !self._height_bound.get() {
            self._height_bound.set(crate::section_layout::bind_height(
                ctx,
                "steerable_content",
                &self.content_height,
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
            (Edit::Picker, APPLY_MS + 800.0)
        } else {
            Edit::at(self.elapsed, gpu)
        };
        let applied = within >= APPLY_MS;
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
        let message = if within >= PROMPT_MS {
            edit.prompt()
        } else {
            ""
        };
        for (prompt, active) in [
            (&self.title_prompt, title || edit == Edit::Reset),
            (&self.background_prompt, edit == Edit::Skin),
            (&self.subtitle_prompt, edit == Edit::Subtitle),
            (&self.picker_prompt, edit == Edit::Picker),
        ] {
            let text = if active { message } else { "" };
            if prompt.get() != text {
                prompt.set(text.to_owned());
            }
        }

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
        let change = ease((within - APPLY_MS) / 400.0);
        self.enlargement.set_if_neq(match edit {
            Edit::Type => 0.0,
            Edit::Grow => 0.32 * change,
            Edit::Reset => 0.32 * (1.0 - change),
            _ => 0.32,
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
        self.roll.set_if_neq(ease((within - PROMPT_MS) / 240.0));
        self.material_time
            .set_if_neq(if !still && matches!(mode, 2 | 4) {
                self.elapsed / 1000.0
            } else {
                0.0
            });
        self.sweep.set_if_neq(if edit == Edit::Foil {
            ease((within - APPLY_MS) / 1480.0)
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
    pub roll: Property<f64>,
    pub message: Property<String>,
    pub light_mode: Property<bool>,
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
    pub wrap_origin: Property<f64>,
    pub side_prompt: Property<bool>,
    pub mode: Property<usize>,
    #[pax(rust)]
    advances: Vec<f64>,
    pub prompt: Property<String>,
    pub roll: Property<f64>,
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
        self.side_prompt.set_if_neq(!compact || available >= 580.0);
        let ems = if compact {
            self.wrap_origin.get()
        } else {
            self.advances.last().copied().unwrap_or(1.0)
        };
        // Reserve the widest reply and its gutter through every desktop beat.
        let type_width = if compact {
            available
        } else {
            (available - 268.0).max(1.0)
        };
        let base_font = (if compact { 42.0_f64 } else { 58.0_f64 }).min(type_width / (ems * 1.32));
        let font = base_font * (1.0 + self.enlargement.get());
        // The traced E starts 0.07em right of the origin and reaches 0.72em
        // above the baseline. Grow about that ink corner inside the handles.
        self.text_x.set_if_neq(9.0 + 0.07 * (base_font - font));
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

    pub fn prompt_width(message: String) -> f64 {
        match message.as_str() {
            "Bigger." => 109.2,
            "Back to the original." => 231.4,
            _ => 189.8,
        }
    }

    pub fn depth(seconds: f64, ordinal: usize, font_px: f64) -> f64 {
        (0.16 + 0.13 * (seconds * 3.0 - ordinal as f64 * 0.52).sin()) * font_px
    }
}
