use pax_kit::*;

// Only FeatureStudy owns a clock. These small drawings consume its visible phase.
#[pax]
#[file("feature_gallery/instrument_ink.pax")]
pub struct InstrumentInk {
    pub light_mode: Property<bool>,
}

#[pax]
#[file("feature_gallery/composing_stick.pax")]
pub struct ComposingStick {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[pax]
#[file("feature_gallery/index_dividers.pax")]
pub struct IndexDividers {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[pax]
#[file("feature_gallery/paperclip_proof.pax")]
pub struct PaperclipProof {
    pub light_mode: Property<bool>,
    pub registered: Property<f64>,
    pub bend: Property<f64>,
}

#[pax]
#[file("feature_gallery/duck_pond.pax")]
pub struct DuckPond {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
    pub depth: Property<usize>,
}

#[pax]
#[file("feature_gallery/moon_finder.pax")]
pub struct MoonFinder {
    pub light_mode: Property<bool>,
    pub plate: Property<usize>,
    pub turn: Property<f64>,
}

#[pax]
#[file("feature_gallery/ticket_punch.pax")]
pub struct TicketPunch {
    pub light_mode: Property<bool>,
    pub position: Property<f64>,
    pub press: Property<f64>,
    pub selected: Property<usize>,
    pub count: Property<usize>,
    pub branch: Property<bool>,
}

#[pax]
#[has_helpers]
#[file("feature_gallery/shop_bell.pax")]
pub struct ShopBell {
    pub light_mode: Property<bool>,
    pub phase: Property<f64>,
    pub open: Property<bool>,
    pub flip: Property<f64>,
    pub struck_at: Property<f64>,
}

impl ShopBell {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let open = self.open.local();
        let phase = self.phase.local();
        let struck = self.struck_at.local();
        struck.set(-10.0);
        let previous = std::cell::Cell::new(open.get());
        ctx.subscribe(&[open.untyped()], move || {
            if previous.replace(open.get()) != open.get() {
                struck.set(phase.get());
            }
        });
    }
}

#[helpers]
impl ShopBell {
    pub fn swing(phase: f64, struck_at: f64) -> f64 {
        let t = phase - struck_at;
        if phase < 0.0 || !(0.0..1.35).contains(&t) {
            return 0.0;
        }
        32.0 * (t * 13.0).sin() * (1.0 - t / 1.35).powi(2)
    }
}

#[pax]
#[file("feature_gallery/pocket_guide.pax")]
pub struct PocketGuide {
    pub light_mode: Property<bool>,
    pub spread: Property<f64>,
    pub edition: Property<String>,
}

impl PocketGuide {
    pub fn mount(&mut self, _: &NodeContext) {
        self.edition.set(concat!("v", env!("CARGO_PKG_VERSION")).into());
    }
}

struct HarborTide(LocalProperty<f64>);
impl Store for HarborTide {}

#[pax]
#[file("feature_gallery/tide_harbor.pax")]
pub struct TideHarbor {
    pub light_mode: Property<bool>,
    pub level: Property<f64>,
}

impl TideHarbor {
    pub fn mount(&mut self, ctx: &NodeContext) {
        ctx.provide_store(HarborTide(self.level.local()))
            .expect("the harbor provides its own tide");
    }
}

#[pax]
#[file("feature_gallery/tide_boat.pax")]
pub struct TideBoat {
    pub level: Property<f64>,
}

#[pax]
#[file("feature_gallery/tide_clock.pax")]
pub struct TideClock {
    pub level: Property<f64>,
}

impl HarborTide {
    fn subscribe(&self) -> LocalProperty<f64> {
        let level = self.0.clone();
        let deps = [level.untyped()];
        LocalProperty::computed(move || level.get(), &deps)
    }
}

fn harbor_level(ctx: &NodeContext) -> LocalProperty<f64> {
    ctx.with_store(|tide: &mut HarborTide| tide.subscribe())
        .expect("the tide instruments belong to a harbor")
}

impl TideBoat {
    pub fn mount(&mut self, ctx: &NodeContext) {
        self.level.replace_with(harbor_level(ctx));
    }
}

impl TideClock {
    pub fn mount(&mut self, ctx: &NodeContext) {
        self.level.replace_with(harbor_level(ctx));
    }
}

#[pax]
#[has_helpers]
#[file("feature_gallery/paper_theater.pax")]
pub struct PaperTheater {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[helpers]
impl PaperTheater {
    // Project only this stage's paper flats, not the site's root camera.
    pub fn offset(travel: f64, depth: f64) -> f64 {
        (0.5 - travel) * 56.0 * 80.0 / (80.0 + depth)
    }
}

#[pax]
#[file("feature_gallery/pivot_dials.pax")]
pub struct PivotDials {
    pub travel: Property<f64>,
    pub light_mode: Property<bool>,
}

#[pax]
#[file("feature_gallery/film_mounts.pax")]
pub struct FilmMounts {
    pub travel: Property<f64>,
    pub light_mode: Property<bool>,
}

#[pax]
#[file("feature_gallery/type_keys.pax")]
pub struct TypeKeys {
    pub playhead: Property<f64>,
    pub light_mode: Property<bool>,
}

#[pax]
#[file("feature_gallery/type_key.pax")]
pub struct TypeKey {
    pub letter: Property<String>,
}

#[cfg(test)]
mod harbor_and_theater_tests {
    use super::*;

    #[test]
    fn tide_reaches_both_instruments_without_leaking_between_harbors() {
        let graph = pax_kit::api::properties::PropertyGraph::new(|| {});
        let _owner = graph.enter();
        let harbor = TideHarbor::default();
        let tide = HarborTide(harbor.level.local());
        let boat = TideBoat::default();
        let clock = TideClock::default();
        boat.level.replace_with(tide.subscribe());
        clock.level.replace_with(tide.subscribe());
        let other = TideHarbor::default();
        for level in [0.1, 0.9, 0.4] {
            harbor.level.set(level);
            graph.import();
            assert_eq!((boat.level.local().get(), clock.level.local().get()), (level, level));
            assert_eq!(other.level.get(), 0.0);
        }
    }

    #[test]
    fn nearby_flats_cross_more_of_the_stage_than_distant_ones() {
        let travel = |depth| PaperTheater::offset(0.0, depth) - PaperTheater::offset(1.0, depth);
        assert!(travel(5.0) > travel(95.0) && travel(95.0) > travel(480.0));
        assert_eq!(PaperTheater::offset(0.5, 95.0), 0.0);
    }
}

#[pax]
#[file("feature_gallery/dollhouse.pax")]
pub struct Dollhouse {
    pub light_mode: Property<bool>,
    pub room: Property<usize>,
}

#[pax]
#[has_helpers]
#[file("feature_gallery/letterpress.pax")]
pub struct Letterpress {
    pub light_mode: Property<bool>,
    pub mono: Property<bool>,
    pub mono_tray: Property<bool>,
    pub pressure: Property<f64>,
    pub tray_offset: Property<f64>,
}

#[helpers]
impl Letterpress {
    pub fn face(mono: bool) -> Font {
        let (family, url) = if mono {
            ("IBM Plex Mono", "assets/fonts/IBMPlexMono-Medium.ttf")
        } else {
            ("Manrope", "assets/fonts/Manrope.ttf")
        };
        Font::Web(family.into(), url.into(), FontStyle::Normal, FontWeight::Medium)
    }
}

#[pax]
#[file("feature_gallery/coat_ticket.pax")]
pub struct CoatTicket {
    pub number: Property<usize>,
    pub punched: Property<bool>,
}

impl CoatTicket {
    pub fn mount(&mut self, _: &NodeContext) {
        // Stamp it once. The ticket's key, not its new position, preserves the punch.
        self.punched.set(self.number.get() == 2);
    }
}

#[pax]
#[file("feature_gallery/slide_projector.pax")]
pub struct SlideProjector {
    pub light_mode: Property<bool>,
    pub selected: Property<usize>,
}

#[pax]
#[file("feature_gallery/gate_board.pax")]
pub struct GateBoard {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
    pub departing: Property<bool>,
}

#[pax]
#[file("feature_gallery/gate_face.pax")]
pub struct GateFace {
    pub departing: Property<bool>,
}

#[pax]
#[file("feature_gallery/mesh_postcard.pax")]
pub struct MeshPostcard {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[pax]
#[file("feature_gallery/field_tag.pax")]
pub struct FieldTag {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
    /// Editable name, kept independent of the animation so it survives each swing.
    pub passenger: Property<String>,
}

#[pax]
#[file("feature_gallery/watch_cradle.pax")]
pub struct WatchCradle {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
    pub phase: Property<f64>,
}

#[pax]
#[file("feature_gallery/pocket_watch.pax")]
pub struct PocketWatch {
    pub phase: Property<f64>,
}

#[pax]
#[file("feature_gallery/departure_board.pax")]
pub struct DepartureBoard {
    pub light_mode: Property<bool>,
    pub phase: Property<f64>,
}

#[pax]
#[file("feature_gallery/reader_study.pax")]
pub struct ReaderStudy {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[pax]
#[file("feature_gallery/feature_poster.pax")]
pub struct FeaturePoster {
    pub sleeve_only: Property<bool>,
}

#[pax]
#[file("feature_gallery/pinball.pax")]
pub struct Pinball {
    pub score: Property<usize>,
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[pax]
#[file("feature_gallery/coin_tray.pax")]
pub struct CoinTray {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[pax]
#[file("feature_gallery/cuckoo_clock.pax")]
pub struct CuckooClock {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
    pub door: Property<f64>,
    pub bird: Property<bool>,
}

#[pax]
#[file("feature_gallery/bookshelf.pax")]
pub struct Bookshelf {
    pub light_mode: Property<bool>,
    pub items: Property<Vec<usize>>,
}

#[pax]
#[file("feature_gallery/race_plate.pax")]
pub struct RacePlate {
    pub light_mode: Property<bool>,
    pub leg: Property<usize>,
}

#[pax]
#[file("feature_gallery/deli_slip.pax")]
pub struct DeliSlip {
    pub light_mode: Property<bool>,
    pub full: Property<bool>,
}

#[pax]
#[file("feature_gallery/jewel_trays.pax")]
pub struct JewelTrays {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[pax]
#[file("feature_gallery/portrait_locket.pax")]
pub struct PortraitLocket {
    pub has_portrait: Property<bool>,
    pub light_mode: Property<bool>,
    pub phase: Property<f64>,
    pub closed: Property<f64>,
}

#[pax]
#[file("feature_gallery/source_windmill.pax")]
pub struct SourceWindmill {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
    pub turn: Property<f64>,
}

#[pax]
#[file("feature_gallery/mixing_desk.pax")]
pub struct MixingDesk {
    pub light_mode: Property<bool>,
    pub crossing: Property<f64>,
    pub finger_y: Property<f64>,
    pub fader: Property<f64>,
}

#[pax]
#[file("feature_gallery/map_desk.pax")]
pub struct MapDesk {
    pub light_mode: Property<bool>,
    pub travel: Property<f64>,
}

#[pax]
#[file("feature_gallery/cat_portrait.pax")]
pub struct CatPortrait {}
