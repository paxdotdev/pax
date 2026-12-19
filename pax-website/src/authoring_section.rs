use crate::{hero_outlines::paper_ink::Print, paper_vortex::PaperVortex, SiteTheme};
use increment_cube::IncrementCube;
use pax_kit::*;

#[pax]
#[file("authoring_section.pax")]
pub struct AuthoringSection {
    pub light_mode: Property<bool>,
    pub content_height: Property<f64>,
    pub compact: Property<bool>,
    pub sources: Property<Vec<ExampleSource>>,
    pub selected_source: Property<usize>,
    pub source_open: Property<bool>,
    pub reduced_motion: Property<bool>,
    pub cube_count: Property<u64>,
    pub gpu: Property<bool>,
    pub animate: Property<bool>,
    pub offset: Property<f64>,
    pub sheet_height: Property<f64>,
    pub stage_height: Property<f64>,
    pub margin: Property<f64>,
    pub top: Property<f64>,
    pub lead: Property<f64>,
    pub body: Property<f64>,
    pub title_size: Property<f64>,
    pub body_size: Property<f64>,
    pub ink: Property<Vec<PathElement>>,
    pub pose: Property<FoldPose>,
}

#[pax]
#[derive(PartialEq)]
pub struct FoldPose {
    pub tension: f64,
    pub release: f64,
    pub entrance: f64,
    pub demo_y: f64,
    pub source_x: f64,
    pub source_y: f64,
    pub focus_y: f64,
}

#[derive(Clone, Copy)]
struct Sheet {
    width: f64,
    height: f64,
    stage: f64,
    start: f64,
    trigger: f64,
    compact: bool,
}

impl Sheet {
    fn new(width: f64, viewport: f64, bottom: f64, animate: bool) -> Self {
        let compact = width < 900. && width < viewport;
        let stage = (viewport - 82.).max(320.);
        let intro = if animate {
            (0.93 * viewport).max(bottom + 64.)
        } else {
            bottom + 32.
        };
        // Finish reading before gathering the ink. Keep the knot near
        // the lower middle of the viewport, even when the text wraps.
        let start = (bottom + 32. - viewport).max(-0.12 * viewport);
        let trigger = intro - viewport * if compact { 0.41 } else { 0.24 };
        Self {
            width,
            height: intro + stage,
            stage,
            start,
            trigger,
            compact,
        }
    }

    fn tension(self, offset: f64) -> f64 {
        ((offset - self.start) / (self.trigger - self.start)).clamp(0., 1.)
    }

    fn released(tension: f64, was_open: bool) -> bool {
        tension >= 1. || (was_open && tension > 0.83)
    }

    fn pose(self, tension: f64, release: f64) -> FoldPose {
        let segment = |a: f64, b: f64| ((release - a) / (b - a)).clamp(0., 1.);
        // Sample the cube's existing launch, apex and impact poses at
        // 90, 240 and 480 ms. The cube owns the easing between them.
        let progress = 0.39
            + 0.21 * segment(0.12, 0.32)
            + 0.20 * segment(0.32, 0.64)
            + 0.20 * segment(0.64, 1.);
        let slide = segment(0.4, 0.96);
        let demo_y = self.height - self.stage;
        FoldPose {
            tension: tension.max((release * 8.).min(1.)),
            release,
            entrance: if release >= 1. { 0. } else { 1. - progress },
            demo_y,
            focus_y: demo_y + self.stage * if self.compact { 0.25 } else { 0.5 },
            source_x: if self.compact {
                0.
            } else {
                self.width * (0.5 + 0.5 * (1. - slide).powi(3))
            },
            source_y: if self.compact { self.stage / 2. } else { 0. },
        }
    }
}

impl AuthoringSection {
    pub fn handle_mount(&mut self, ctx: &NodeContext) {
        if let Ok(reduced) =
            ctx.with_store(|motion: &mut crate::site_theme::ReducedMotion| motion.0.clone())
        {
            let deps = [reduced.untyped()];
            self.reduced_motion
                .replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
        let viewport = ctx.viewport.clone();
        let gpu = self.gpu.local();
        let reduced = self.reduced_motion.local();
        let deps = [viewport.untyped(), gpu.untyped(), reduced.untyped()];
        let animate = self.animate.local();
        let compact = self.compact.local();
        let content_height = self.content_height.local();
        let sheet_height = self.sheet_height.local();
        let stage_height = self.stage_height.local();
        let margin = self.margin.local();
        let top = self.top.local();
        let lead = self.lead.local();
        let body = self.body.local();
        let title_size = self.title_size.local();
        let body_size = self.body_size.local();
        let ink = self.ink.local();
        let printed_bottom = LocalProperty::new(0.);
        let bottom = printed_bottom.clone();
        let arrange = move || {
            let view = viewport.get();
            let enabled = gpu.get() && !reduced.get();
            let print = Print::layout(view.width, view.height, enabled);
            let sheet = Sheet::new(view.width, view.height, print.bottom, enabled);
            bottom.set_if_neq(print.bottom);
            compact.set_if_neq(sheet.compact);
            animate.set_if_neq(enabled);
            stage_height.set_if_neq(sheet.stage);
            sheet_height.set_if_neq(sheet.height);
            content_height.set_if_neq(sheet.height.ceil());
            margin.set_if_neq(if view.width < 900. {
                24.
            } else {
                (view.width * 0.06).round()
            });
            top.set_if_neq(print.top);
            lead.set_if_neq(print.lead);
            body.set_if_neq(print.body);
            title_size.set_if_neq(print.title_size);
            body_size.set_if_neq(print.body_size);
            ink.set(print.ink);
        };
        arrange();
        ctx.subscribe(&deps, arrange);

        let viewport = ctx.viewport.clone();
        let offset = self.offset.local();
        let animate = self.animate.local();
        let deps = [
            viewport.untyped(),
            offset.untyped(),
            animate.untyped(),
            printed_bottom.untyped(),
        ];
        let release = LocalProperty::new(0.0_f64);
        let clock = release.clone();
        let layout = viewport.clone();
        let bottom = printed_bottom.clone();
        let scroll = offset.clone();
        let enabled = animate.clone();
        let open = std::cell::Cell::new(false);
        let update = move || {
            let view = layout.get();
            let active = enabled.get();
            let sheet = Sheet::new(view.width, view.height, bottom.get(), active);
            let y = scroll.get();
            let next = !active || Sheet::released(sheet.tension(y), open.get());
            let changed = open.replace(next) != next;
            let target = if next { 1. } else { 0. };
            if !active || y >= sheet.height || y <= sheet.start {
                if changed || clock.get() != target {
                    clock.cancel_transitions();
                    clock.set_if_neq(target);
                }
            } else if changed {
                let ms = if next { 750. } else { 430. };
                clock.cancel_transitions();
                clock.ease_to(
                    target,
                    Duration::Milliseconds((ms * (target - clock.get()).abs()).max(1.).into()),
                    EasingCurve::Linear,
                );
            }
        };
        update();
        ctx.subscribe(&deps, update);
        let mut deps = deps.to_vec();
        deps.push(release.untyped());
        self.pose.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                let view = viewport.get();
                let sheet =
                    Sheet::new(view.width, view.height, printed_bottom.get(), animate.get());
                sheet.pose(sheet.tension(offset.get()), release.get())
            },
            &deps,
            PartialEq::eq,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_gathers_then_a_single_clock_releases_the_cube() {
        for (w, h) in [(1280., 760.), (390., 844.), (720., 360.)] {
            let print = Print::layout(w, h, true);
            let sheet = Sheet::new(w, h, print.bottom, true);
            assert!(sheet.trigger > sheet.start);
            assert_eq!(sheet.tension(sheet.trigger), 1.);
            assert_eq!(sheet.tension(sheet.start), 0.);
            let before = sheet.pose(0., 0.);
            let pop = sheet.pose(1., 0.12);
            let end = sheet.pose(1., 1.);
            assert_eq!(before.demo_y, end.demo_y);
            assert!(before.demo_y > print.bottom);
            assert_eq!(before.entrance, pop.entrance);
            assert_eq!(before.source_x, sheet.pose(1., 0.4).source_x);
            assert_eq!(sheet.pose(1., 0.96).source_x, end.source_x);
            assert!((pop.entrance - 0.61).abs() < 1e-6);
            assert_eq!(end.entrance, 0.);
            assert_eq!(end.source_x, if sheet.compact { 0. } else { w / 2. });
            assert_eq!(before.source_y, end.source_y);
            assert_eq!(pop.source_x, before.source_x);
            assert!((0.5..0.8).contains(&((pop.focus_y - sheet.trigger) / h)));
        }
        assert!(!Sheet::released(0.96, false));
        assert!(Sheet::released(1., false));
        assert!(Sheet::released(0.96, true));
        assert!(!Sheet::released(0.8, true));
    }

    #[test]
    fn without_motion_the_copy_precedes_the_working_demo() {
        let print = Print::layout(390., 844., false);
        assert!(print.ink.is_empty());
        let sheet = Sheet::new(390., 844., print.bottom, false);
        let pose = sheet.pose(0., 1.);
        assert_eq!(pose.entrance, 0.);
        assert!(pose.demo_y > print.bottom);
        assert_eq!(pose.demo_y + sheet.stage, sheet.height);
    }

    #[test]
    fn the_hero_curtain_ends_above_the_themed_language_and_cube_section() {
        let hero = include_str!("hero_section.pax");
        assert_eq!(hero.matches("<HeroCurtain").count(), 1);
        let curtain = hero
            .split_once("<HeroCurtain")
            .unwrap()
            .1
            .split_once("/>")
            .unwrap()
            .0;
        for attribute in ["class=\"hero_sweep\"", "width=100%", "height=100%"] {
            assert!(curtain.contains(attribute));
        }

        let section = include_str!("authoring_section.pax");
        assert!(!section.contains("<Overlay"));
        // A child scroll surface would composite the ivory room over the
        // contracting cloth, even while the cube itself has zero scale.
        assert!(!section.contains("<Scroller"));
        assert!(!section.contains("<HeroCurtain"));
        assert!(!section.contains("<Impressionist"));
        assert!(!section.contains("<WetPane"));
        assert!(section.contains("<Rectangle class=\"site_ink\""));
        assert!(section.contains("id=authoring_intro"));
        assert!(section.contains("id=cube_stage"));
        assert!(section.contains("<PaperVortex"));
        assert!(section.contains("<ExampleSourceViewer"));
    }
}
