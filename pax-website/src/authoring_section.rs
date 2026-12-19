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
    pub progress: f64,
    pub sheet_y: f64,
    pub demo_y: f64,
    pub cube_x: f64,
    pub cube_y: f64,
    pub source_x: f64,
    pub source_y: f64,
}

#[derive(Clone, Copy)]
struct Sheet {
    width: f64,
    height: f64,
    stage: f64,
    travel: f64,
    start: f64,
    compact: bool,
}

impl Sheet {
    fn new(width: f64, viewport: f64, bottom: f64, animate: bool) -> Self {
        let compact = width < 900. && width < viewport;
        // Leave the tab bar just below the floating navigation. On short
        // screens let visitors read through the last line before we pin.
        let rest = (viewport - 82.).max(320.);
        let stage = if animate {
            rest.max(bottom + 32.)
        } else {
            rest
        };
        let height = if animate { stage } else { bottom + 32. + stage };
        let travel = if animate {
            (viewport * 0.96).max(360.)
        } else {
            0.
        };
        Self {
            width,
            height,
            stage,
            travel,
            start: stage - viewport,
            compact,
        }
    }

    fn pose(self, offset: f64) -> FoldPose {
        // Never write back to the document scroller. Backtracking samples
        // exactly the same paper, rigid body and source poses as entry.
        let p = if self.travel > 0. {
            ((offset - self.start) / self.travel).clamp(0., 1.)
        } else {
            1.
        };
        let remaining = |start: f64, end: f64| {
            let t = ((p - start) / (end - start)).clamp(0., 1.);
            1. - t * t * (3. - 2. * t)
        };
        let lift = remaining(0.49, 0.83);
        let slide = remaining(0.61, 0.93);
        let (cube_x, cube_y, source_x, source_y) = if self.compact {
            (
                0.,
                self.stage * 0.25 * lift,
                0.,
                self.stage * 0.5 * (1. + slide),
            )
        } else {
            (
                self.width * 0.15 * lift,
                0.,
                self.width * 0.5 * (1. + slide),
                0.,
            )
        };
        FoldPose {
            progress: p,
            // Before and after, place the sheet in document coordinates.
            // During the fold the Overlay needs only a constant viewport Y.
            sheet_y: if p == 0. {
                0.
            } else if p == 1. {
                self.travel
            } else {
                -self.start
            },
            demo_y: self.height - self.stage,
            cube_x,
            cube_y,
            source_x,
            source_y,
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
            content_height.set_if_neq((sheet.height + sheet.travel).ceil());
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
        self.pose.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                let view = viewport.get();
                Sheet::new(view.width, view.height, printed_bottom.get(), animate.get())
                    .pose(offset.get())
            },
            &deps,
            PartialEq::eq,
        ));

        let pose = self.pose.local();
        let context = ctx.clone();
        let pinned = std::cell::Cell::new(false);
        ctx.subscribe(&[pose.untyped()], move || {
            let progress = pose.get().progress;
            let pin = progress > 0. && progress < 1.;
            if pin == pinned.get() {
                return;
            }
            let transfer = || -> Result<(), NodeError> {
                let root = context.app_root()?;
                let sheet = root.query("#authoring_content").one()?;
                if pin {
                    sheet.move_to_append_child(&root.query("#authoring_pin").one()?)
                } else {
                    sheet.move_to_home()
                }
            };
            match transfer() {
                Ok(()) => pinned.set(pin),
                Err(error) => log::warn!("Could not transfer the paper stage: {error}"),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_reverses_without_drift_and_releases_the_flat_viewer() {
        for (w, h) in [(1280., 760.), (390., 844.), (720., 360.)] {
            let print = Print::layout(w, h, true);
            assert!(!print.ink.is_empty());
            let sheet = Sheet::new(w, h, print.bottom, true);
            assert!(print.bottom < sheet.height);
            let half = sheet.start + sheet.travel / 2.;
            let during = sheet.pose(half);
            let end = sheet.pose(9999.);
            assert_eq!(end.progress, 1.);
            assert_eq!((end.cube_x, end.cube_y), (0., 0.));
            assert_eq!(
                (end.source_x, end.source_y),
                if sheet.compact {
                    (0., sheet.stage / 2.)
                } else {
                    (w / 2., 0.)
                }
            );
            assert_eq!(sheet.pose(-9999.).progress, 0.);
            assert!(sheet.pose(half) == during);
            assert_eq!(sheet.pose(sheet.start).sheet_y, 0.);
            assert_eq!(during.sheet_y, -sheet.start);
            assert_eq!(sheet.pose(half + 1.).sheet_y, during.sheet_y);
            assert_eq!(end.sheet_y, sheet.travel);
            assert_eq!(end.sheet_y - (sheet.start + sheet.travel), during.sheet_y);
        }
    }

    #[test]
    fn without_motion_the_copy_precedes_the_working_demo() {
        let print = Print::layout(390., 844., false);
        assert!(print.ink.is_empty());
        let sheet = Sheet::new(390., 844., print.bottom, false);
        let pose = sheet.pose(0.);
        assert!(pose == sheet.pose(1200.));
        assert_eq!(pose.progress, 1.);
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
