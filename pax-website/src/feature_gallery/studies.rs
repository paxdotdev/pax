use super::instruments::{
    Bookshelf, CoatTicket, CoinTray, ComposingStick, CuckooClock, DeliSlip, DepartureBoard,
    Dollhouse, DuckPond, FieldTag, FilmMounts, GateBoard, IndexDividers, JewelTrays, Letterpress,
    MapDesk, MeshPostcard, MixingDesk, MoonFinder, PaperclipProof, PaperTheater, Pinball, PivotDials,
    PocketGuide, PortraitLocket, RacePlate, ReaderStudy, ShopBell, SlideProjector, SourceWindmill,
    TicketPunch, TideHarbor, TypeKeys, WatchCradle,
};
use crate::site_theme::ReducedMotion;
use pax_kit::*;

/// Bounded, grayscale demonstrations for the feature rail. Each instance mounts
/// only its selected study and advances only while its artboard is visible.
#[pax]
#[file("feature_gallery/studies.pax")]
pub struct FeatureStudy {
    pub light_mode: Property<bool>,
    pub kind: Property<String>,
    pub progress: Property<f64>,
    pub alternate: Property<bool>,
    pub present: Property<bool>,
    pub phase: Property<f64>,
    pub slide: Property<usize>,
    pub crossing: Property<f64>,
    pub finger_y: Property<f64>,
    pub fader: Property<f64>,
    pub score: Property<usize>,
    pub has_portrait: Property<bool>,
    pub items: Property<Vec<usize>>,
    pub quantity: Property<usize>,
    pub total: Property<usize>,
    pub _visible: Property<bool>,
    pub _last_ms: Property<f64>,
    pub reduced_motion: Property<bool>,
}

impl FeatureStudy {
    pub fn mount(&mut self, ctx: &NodeContext) {
        if let Ok(reduced) = ctx.with_store(|motion: &mut ReducedMotion| motion.0.clone()) {
            let deps = [reduced.untyped()];
            self.reduced_motion
                .replace_with(LocalProperty::computed(move || reduced.get(), &deps));
        }
        if self.kind.get() == "computed" {
            let quantity = self.quantity.local();
            let dependencies = [quantity.untyped()];
            self.total.replace_with(LocalProperty::computed(
                move || 12 * quantity.get(),
                &dependencies,
            ));
        }
        if self.kind.get() == "keys" {
            let slide = self.slide.local();
            let deps = [slide.untyped()];
            self.items.replace_with(LocalProperty::computed(
                move || {
                    let mut keys = vec![1, 2, 3];
                    keys.rotate_right(slide.get() % 3);
                    keys
                },
                &deps,
            ));
        }
        self._last_ms.set(ctx.elapsed_time_millis() as f64);
        if self.kind.get() == "hot" {
            self.score.set(7);
        }
        self.phase.set(1.5);
        self.update_picture();
    }

    pub fn visibility(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        super::sync_clock_visibility(&self._visible, &self._last_ms, event.current.is_in_viewport(), || {
            ctx.elapsed_time_millis() as f64
        });
    }

    pub fn on_pre_render(&mut self, ctx: &NodeContext) {
        if !self._visible.get() || self.reduced_motion.get() {
            return;
        }
        let now = ctx.elapsed_time_millis() as f64;
        let dt = ((now - self._last_ms.get()) / 1000.0).clamp(0.0, 0.05);
        self._last_ms.set(now);
        self.phase
            .set((self.phase.get() + dt).rem_euclid(study_period(&self.kind.get())));
        self.update_picture();
    }

    fn update_picture(&mut self) {
        let phase = self.phase.get();
        if matches!(self.kind.get().as_str(), "keys" | "slots" | "route") {
            self.slide.set_if_neq((phase / 1.8) as usize % 3);
            return;
        }
        match self.kind.get().as_str() {
            "easing" => return, // The three authored keyframe tracks read phase directly.
            "svg" => {
                self.crossing.set_if_neq(stroke(phase, 0.25, 1.6) - stroke(phase, 5.2, 6.2));
                self.progress.set_if_neq(stroke(phase, 1.8, 3.1) - stroke(phase, 4.0, 5.15));
                return;
            }
            "pond" => {
                // Sample water, body, then the overlap of bill and head. No inspector queries.
                let travel = 0.55 * stroke(phase, 0.45, 1.55) + 0.45 * stroke(phase, 2.45, 3.45)
                    - stroke(phase, 5.1, 6.25);
                self.slide.set_if_neq(if travel > 0.94 { 2 } else if travel > 0.30 { 1 } else { 0 });
                self.progress.set_if_neq(travel);
                return;
            }
            "moon" => {
                let beat = phase.rem_euclid(1.6);
                self.progress.set_if_neq(stroke(beat, 0.15, 0.85));
                self.slide.set_if_neq([0, 1, 2, 1][(((phase + 1.0) / 1.6) as usize) % 4]);
                return;
            }
            "tickets" => {
                let (cursor, count, branch, position, pressure) = ticket_pose(phase);
                self.slide.set_if_neq(cursor);
                self.quantity.set_if_neq(count);
                self.alternate.set_if_neq(branch);
                self.progress.set_if_neq(position);
                self.crossing.set_if_neq(pressure);
                return;
            }
            "bell" => {
                let t = phase.rem_euclid(3.2);
                self.present.set_if_neq((0.42..3.62).contains(&phase));
                self.progress.set_if_neq(1.0 - 0.88 * (stroke(t, 0.12, 0.42) - stroke(t, 0.42, 0.72)));
                return;
            }
            "fonts" => {
                // Swap trays between strokes; change the printed sheet only on contact.
                let beat = phase.rem_euclid(3.2);
                self.progress.set_if_neq(stroke(beat, 0.75, 1.2) - stroke(beat, 1.35, 1.9));
                self.crossing.set_if_neq(1.0 - stroke(beat, 0.05, 0.65) + stroke(beat, 2.55, 3.15));
                self.alternate.set_if_neq(phase < 3.2);
                self.present.set_if_neq((1.2..4.4).contains(&phase));
                return;
            }
            "hot" => {
                let travel = study_progress(phase);
                if (self.progress.get() < 0.5) != (travel < 0.5) {
                    self.score.set((self.score.get() + 1) % 100);
                }
                self.progress.set_if_neq(travel);
                return;
            }
            "classes" => {
                self.slide
                    .set_if_neq((phase / (study_period("classes") / 3.0)) as usize);
                return;
            }
            "photo_picker" => {
                if phase >= 1.6 {
                    self.has_portrait.set_if_neq(true);
                }
                // Dismiss after choosing, reopen, then dismiss again without replacing the portrait.
                self.progress.set_if_neq(
                    stroke(phase, 1.6, 2.2) - stroke(phase, 4.2, 4.8) + stroke(phase, 5.25, 5.75)
                        - stroke(phase, 5.95, 6.4),
                );
                return;
            }
            "touch_capture" => {
                let (crossing, finger_y, fader) = mixer_pose(phase);
                self.crossing.set_if_neq(crossing);
                self.finger_y.set_if_neq(finger_y);
                self.fader.set_if_neq(fader);
                return;
            }
            "cursors" => {
                // Three stops: the map margin, its name and its resize handle.
                self.progress.set_if_neq(
                    0.48 * stroke(phase, 0.5, 1.35) + 0.52 * stroke(phase, 2.35, 3.3)
                        - stroke(phase, 4.9, 6.2),
                );
                return;
            }
            _ => {}
        }
        self.progress.set_if_neq(study_progress(phase));
        let alternate = phase >= study_period(&self.kind.get()) / 2.0;
        self.alternate.set_if_neq(alternate);
        if self.kind.get() == "computed" {
            self.quantity.set_if_neq(if alternate { 3 } else { 2 });
        }
        // The interrupted study reverses before the one-second exit completes.
        self.present.set_if_neq(if self.kind.get() == "interrupt" {
            !(2.0..2.4).contains(&phase) && !(3.7..4.85).contains(&phase)
        } else {
            !alternate
        });
        if self.kind.get() == "reflow"
            && self.items.read(Vec::len) != (if alternate { 2 } else { 3 })
        {
            self.items
                .set_if_neq(if alternate { vec![0, 2] } else { vec![0, 1, 2] });
        }
    }
}

fn stroke(t: f64, start: f64, end: f64) -> f64 {
    let u = ((t - start) / (end - start)).clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn ticket_pose(phase: f64) -> (usize, usize, bool, f64, f64) {
    // At the fourth stop, Back revisits Market. Only the next punch replaces Pier with Hill.
    let stops = [0, 1, 2, 1, 2];
    let step = (phase / 1.5) as usize % 5;
    let beat = phase.rem_euclid(1.5);
    let before = (step + 4) % 5;
    let travel = stroke(beat, 0.05, 0.55);
    let position = (1.0 - travel) * stops[before] as f64 + travel * stops[step] as f64;
    let printed = if beat < 0.72 { before } else { step };
    let pressure = if step == 3 { 0.0 } else { stroke(beat, 0.55, 0.72) - stroke(beat, 0.8, 1.02) };
    (stops[printed], (printed + 1).min(3), printed == 4, position, pressure)
}

fn mixer_pose(t: f64) -> (f64, f64, f64) {
    let crossing = stroke(t, 1.1, 2.9) - stroke(t, 5.6, 6.35);
    let fader = 0.8 - 0.74 * stroke(t, 0.8, 2.9) + 0.74 * stroke(t, 3.0, 4.6);
    // After release, only the fingertip moves. The A fader stays parked.
    let finger_y = 22.0 + 46.0 * fader - 24.0 * (stroke(t, 4.6, 5.4) - stroke(t, 5.8, 6.35));
    (crossing, finger_y, fader)
}

// Halve idle holds, not the authored motion durations. Discrete illustrations
// have no transition to preserve; enter/reflow keep their 1s/0.5s transitions.
fn study_period(kind: &str) -> f64 {
    match kind {
        "easing" => 3.2,
        "tickets" => 7.5,
        "keys" | "slots" | "route" => 5.4,
        "theme" | "classes" | "autosize" | "computed" => 4.0,
        "enter" => 5.0,
        "reflow" => 4.5,
        "interrupt" => 6.2,
        _ => 6.4,
    }
}

// The 2.4s strokes are unchanged; each 1.6s endpoint hold is now 0.8s.
// The zero hold is split across the loop boundary so there is no reset jump.
fn study_progress(phase: f64) -> f64 {
    let t = if phase < 3.2 {
        (phase - 0.4) / 2.4
    } else {
        (6.0 - phase) / 2.4
    }
    .clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carousel_has_no_live_lighting_or_lit_materials() {
        for template in [
            include_str!("studies.pax"),
            include_str!("gallery.pax"),
            include_str!("tide_harbor.pax"),
            include_str!("composing_stick.pax"),
            include_str!("index_dividers.pax"),
            include_str!("tide_boat.pax"),
            include_str!("tide_clock.pax"),
            include_str!("paperclip_proof.pax"),
            include_str!("duck_pond.pax"),
            include_str!("moon_finder.pax"),
            include_str!("ticket_punch.pax"),
            include_str!("shop_bell.pax"),
            include_str!("pocket_guide.pax"),
            include_str!("paper_theater.pax"),
            include_str!("pivot_dials.pax"),
            include_str!("film_mounts.pax"),
            include_str!("type_keys.pax"),
            include_str!("type_key.pax"),
            include_str!("card.pax"),
            include_str!("paint_demo.pax"),
            include_str!("marquee.pax"),
            include_str!("coat_ticket.pax"),
            include_str!("slide_projector.pax"),
            include_str!("gate_board.pax"),
            include_str!("gate_face.pax"),
            include_str!("mesh_postcard.pax"),
            include_str!("field_tag.pax"),
            include_str!("pocket_watch.pax"),
            include_str!("watch_cradle.pax"),
            include_str!("departure_board.pax"),
            include_str!("reader_study.pax"),
            include_str!("pinball.pax"),
            include_str!("coin_tray.pax"),
            include_str!("cuckoo_clock.pax"),
            include_str!("bookshelf.pax"),
            include_str!("race_plate.pax"),
            include_str!("deli_slip.pax"),
            include_str!("dollhouse.pax"),
            include_str!("letterpress.pax"),
            include_str!("jewel_trays.pax"),
            include_str!("portrait_locket.pax"),
            include_str!("source_windmill.pax"),
            include_str!("mixing_desk.pax"),
            include_str!("map_desk.pax"),
            include_str!("cat_portrait.pax"),
            include_str!("feature_poster.pax"),
            include_str!("instrument_ink.pax"),
        ] {
            assert!(!template.contains("<LightSource"));
            assert!(!template.contains("<StripLight"));
            assert!(!template.contains("<AmbientLight"));
            for material in template.split("Material::").skip(1) {
                assert!(material.starts_with("unlit()"));
            }
        }
    }

    #[test]
    fn every_authored_study_has_a_rendering_branch() {
        let gallery = include_str!("gallery.pax");
        let studies = include_str!("studies.pax");
        let mut count = 0;
        for tail in gallery.split("kind=\"").skip(1) {
            let kind = tail.split('"').next().unwrap();
            assert!(
                studies.contains(&format!("self.kind == \"{kind}\"")),
                "{kind}"
            );
            count += 1;
        }
        assert_eq!(count, 50);
        assert_eq!(gallery.matches("<FeatureCard ").count(), 54);
        assert!(!gallery.contains("&amp;"));
        assert!(!gallery.contains("SiteTheme::cyan"));
    }

    #[test]
    fn ticket_back_revisits_without_punching_then_replaces_forward_ticket() {
        let poses = (0..5).map(|i| ticket_pose(i as f64 * 1.5 + 0.75)).collect::<Vec<_>>();
        assert_eq!(poses.iter().map(|p| (p.0, p.1, p.2)).collect::<Vec<_>>(),
            [(0, 1, false), (1, 2, false), (2, 3, false), (1, 3, false), (2, 3, true)]);
        assert_eq!(poses[3].4, 0.0);
        assert!(poses[4].4 > 0.8);
    }

    #[test]
    fn bell_has_a_transient_response_and_stays_still_in_reduced_motion() {
        assert!(ShopBell::swing(3.55, 3.45) > 18.0);
        assert_eq!(ShopBell::swing(5.0, 3.45), 0.0);
        assert_eq!(ShopBell::swing(0.0, 3.45), 0.0);
        assert_eq!(ShopBell::swing(-10.0, -10.0), 0.0);
    }

    #[test]
    fn study_clock_is_bounded_and_holds_at_each_end() {
        for i in 0..=640 {
            assert!((0.0..=1.0).contains(&study_progress(i as f64 / 100.0)));
        }
        assert_eq!(study_progress(0.0), study_progress(6.4));
        assert_eq!(study_progress(0.4), 0.0);
        assert_eq!(study_progress(2.8), 1.0);
        assert_eq!(study_progress(3.6), 1.0);
        assert_eq!(study_progress(6.0), 0.0);
        assert!((study_progress(1.6) - 0.5).abs() < 1e-9);
        assert!((study_progress(4.8) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn only_the_baggage_tag_contains_a_form_control() {
        assert_eq!(
            include_str!("field_tag.pax").matches("<Textbox ").count(),
            1
        );
        assert!(include_str!("studies.pax").contains("passenger=\"Miso\""));
        for drawing in [
            include_str!("paperclip_proof.pax"),
            include_str!("duck_pond.pax"),
            include_str!("moon_finder.pax"),
            include_str!("ticket_punch.pax"),
            include_str!("shop_bell.pax"),
            include_str!("pocket_guide.pax"),
            include_str!("composing_stick.pax"),
            include_str!("index_dividers.pax"),
            include_str!("tide_harbor.pax"),
            include_str!("tide_boat.pax"),
            include_str!("tide_clock.pax"),
            include_str!("paper_theater.pax"),
            include_str!("pivot_dials.pax"),
            include_str!("film_mounts.pax"),
            include_str!("type_keys.pax"),
            include_str!("type_key.pax"),
            include_str!("coat_ticket.pax"),
            include_str!("slide_projector.pax"),
            include_str!("gate_board.pax"),
            include_str!("gate_face.pax"),
            include_str!("mesh_postcard.pax"),
            include_str!("watch_cradle.pax"),
            include_str!("pocket_watch.pax"),
            include_str!("departure_board.pax"),
            include_str!("reader_study.pax"),
            include_str!("pinball.pax"),
            include_str!("coin_tray.pax"),
            include_str!("cuckoo_clock.pax"),
            include_str!("bookshelf.pax"),
            include_str!("race_plate.pax"),
            include_str!("deli_slip.pax"),
            include_str!("dollhouse.pax"),
            include_str!("letterpress.pax"),
            include_str!("jewel_trays.pax"),
            include_str!("portrait_locket.pax"),
            include_str!("source_windmill.pax"),
            include_str!("mixing_desk.pax"),
            include_str!("map_desk.pax"),
            include_str!("cat_portrait.pax"),
        ] {
            for extra in [
                "<Button",
                "<Textbox",
                "@click=",
                "@tick=",
                "<Overlay",
                "<Impressionist",
            ] {
                assert!(
                    !drawing.contains(extra),
                    "unexpected {extra} in a passive illustration"
                );
            }
        }
        // The initial / reduced-motion pose is an active part of the demonstration.
        assert!((0.35..0.55).contains(&study_progress(1.5)));
    }

    #[test]
    fn pinball_score_survives_both_template_changes_and_the_loop() {
        let mut study = FeatureStudy::default();
        study.kind.set("hot".into());
        study.score.set(7);
        for (t, score) in [(1.5, 7), (2.0, 8), (3.2, 8), (5.0, 9), (0.0, 9)] {
            study.phase.set(t);
            study.update_picture();
            assert_eq!(study.score.get(), score);
        }
    }

    #[test]
    fn leaving_the_fader_lane_does_not_end_the_drag_but_release_does() {
        let (x, _, top) = mixer_pose(2.9);
        let (still_x, _, bottom) = mixer_pose(4.6);
        let (_, lifted, parked) = mixer_pose(5.4);
        assert_eq!(x, 1.0);
        assert_eq!(x, still_x);
        assert!(bottom - top > 0.7);
        assert_eq!(bottom, parked);
        assert!(lifted < mixer_pose(4.6).1);
        assert_eq!(mixer_pose(0.0), mixer_pose(6.4));
    }

    #[test]
    fn stepped_studies_visit_each_slot_once_before_looping() {
        for kind in ["keys", "slots"] {
            let mut study = FeatureStudy::default();
            study.kind.set(kind.into());
            for (phase, expected) in [(0.8, 0), (2.7, 1), (4.5, 2), (5.8, 0)] {
                study.phase.set(phase % study_period(kind));
                study.update_picture();
                assert_eq!(study.slide.get(), expected);
            }
        }
    }

    #[test]
    fn discrete_and_transition_studies_halve_only_their_idle_intervals() {
        assert_eq!(study_period("autosize") / 2.0, 4.0 / 2.0);
        assert_eq!(study_period("theme"), study_period("computed"));
        assert_eq!(study_period("enter") / 2.0 - 1.0, (4.0 - 1.0) / 2.0);
        assert_eq!(study_period("reflow") / 2.0 - 0.5, (4.0 - 0.5) / 2.0);
        let mut study = FeatureStudy::default();
        study.kind.set("interrupt".to_string());
        for (phase, present) in [
            (1.9, true),
            (2.1, false),
            (2.5, true),
            (3.8, false),
            (4.8, false),
            (4.9, true),
        ] {
            study.phase.set(phase);
            study.update_picture();
            assert_eq!(study.present.get(), present);
        }
    }
}
