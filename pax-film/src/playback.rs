use std::ops::Range;

const FPS: u32 = 60;
const OPENING: Range<u32> = 0..3 * FPS + FPS / 2;
const BOOK: Range<u32> = OPENING.end..OPENING.end + 7 * FPS;
const DEVICES: Range<u32> = BOOK.end..BOOK.end + 8 * FPS;
const COMPOSE: Range<u32> = DEVICES.end..DEVICES.end + 25 * FPS;
const ART: Range<u32> = COMPOSE.end..COMPOSE.end + 11 * FPS / 2;
const CLOSE: Range<u32> = ART.end..ART.end + 11 * FPS / 2;

// Keep the same film position when a resize changes the viewport height.
const PX_PER_FRAME: f64 = 5.0;
pub const SCROLL_TRAVEL: f64 = (CLOSE.end - 1) as f64 * PX_PER_FRAME;

// The scene boundaries stay fixed whether reviewing one scene or playing through.
const SCENES: [(&str, Range<u32>); 6] = [
    ("opening", OPENING),
    ("book", BOOK),
    ("devices", DEVICES),
    ("compose", COMPOSE),
    ("art", ART),
    ("close", CLOSE),
];

// Preview follows elapsed time or the native scroll position. Capture owns its own clock.
#[derive(Clone, Debug)]
pub struct Playback {
    range: Range<u32>,
    frame: u32,
    playing_from: Option<(u128, u32)>,
    scrolling: bool,
    pub record_screens: bool,
    #[cfg(target_arch = "wasm32")]
    capture: Option<web_sys::Element>,
}

impl Playback {
    pub fn current_scene(&self) -> (&'static str, u32) {
        Self::scene_at(self.frame)
    }

    fn scene_at(frame: u32) -> (&'static str, u32) {
        SCENES
            .into_iter()
            .find_map(|(name, range)| Self::local_frame(frame, range).map(|local| (name, local)))
            .expect("the scene table covers every frame of the film")
    }

    pub fn scroll_start(&self) -> Option<f64> {
        self.scrolling
            .then_some(f64::from(self.frame) * PX_PER_FRAME)
    }

    pub fn chapter_number(y: f64) -> String {
        let frame = (y.clamp(0.0, SCROLL_TRAVEL) / PX_PER_FRAME).round() as u32;
        let index = SCENES.partition_point(|(_, range)| range.end <= frame);
        format!("{:02}  /  {:02}", index + 1, SCENES.len())
    }

    pub fn scroll_scene(y: f64) -> (&'static str, u32) {
        Self::scene_at((y.clamp(0.0, SCROLL_TRAVEL) / PX_PER_FRAME).round() as u32)
    }

    fn preview(scene: &str, through: bool) -> Self {
        let mut range = SCENES
            .into_iter()
            .find(|(name, _)| *name == scene)
            .map_or(OPENING, |(_, range)| range);
        if through {
            range.end = CLOSE.end;
        }
        Self::new(range)
    }

    fn new(range: Range<u32>) -> Self {
        Self {
            frame: range.start,
            range,
            playing_from: None,
            scrolling: false,
            record_screens: false,
            #[cfg(target_arch = "wasm32")]
            capture: None,
        }
    }

    // Each scene receives its own zero-based playhead, even during overlaps.
    fn local_frame(frame: u32, scene: Range<u32>) -> Option<u32> {
        scene.contains(&frame).then(|| frame - scene.start)
    }

    pub fn ticking(&self) -> bool {
        self.playing_from.is_some() || self.controlled()
    }

    pub fn capture_frame(&self) -> Option<u32> {
        self.controlled().then(|| self.frame - self.range.start)
    }

    #[cfg(any(target_arch = "wasm32", test))]
    fn public_path(path: &str) -> bool {
        matches!(path, "/apps/rust" | "/apps/rust/" | "/apps/rust/index.html")
    }

    pub fn start(now: u128) -> Self {
        let mut player = Self::default();
        #[cfg(target_arch = "wasm32")]
        if let Some(window) = web_sys::window() {
            let query = web_sys::UrlSearchParams::new_with_str(
                &window.location().search().unwrap_or_default(),
            )
            .unwrap();
            // Capture always addresses one scene, even when given a play-through URL.
            let capture = query.has("capture");
            let path = window.location().pathname().unwrap_or_default();
            let play = query.get("play");
            let landing = Self::public_path(&path)
                && play.is_none()
                && !query.has("scene")
                && !query.has("frame");
            let scrolling = landing || play.as_deref() == Some("scroll");
            player = Self::preview(
                &query.get("scene").unwrap_or_default(),
                !capture && (scrolling || play.as_deref() == Some("through")),
            );
            if capture {
                let root = window.document().unwrap().document_element().unwrap();
                root.set_attribute("data-film-scene", player.current_scene().0)
                    .unwrap();
                root.set_attribute("data-film-fps", &FPS.to_string())
                    .unwrap();
                root.set_attribute("data-film-frames", &player.range.len().to_string())
                    .unwrap();
                player.record_screens = player.current_scene().0 == "devices"
                    && query.get("screens").as_deref() == Some("1");
                player.capture = Some(root);
                return player;
            }
            player.scrolling = scrolling;
            if landing {
                // Park on the glint with the title legible. Scrolling back
                // still reaches the first frame of the flag unfurling.
                player.seek(84);
                return player;
            }
            if let Some(frame) = query.get("frame").and_then(|s| s.parse().ok()) {
                player.seek(player.range.start.saturating_add(frame));
                return player;
            }
        }
        player.replay(now);
        player
    }

    fn controlled(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        return self.capture.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        false
    }

    fn seek(&mut self, frame: u32) {
        self.playing_from = None;
        self.frame = frame.clamp(self.range.start, self.range.end - 1);
    }

    pub fn replay(&mut self, now: u128) -> bool {
        if self.scrolling || self.controlled() {
            return false;
        }
        self.frame = self.range.start;
        self.playing_from = Some((now, self.frame));
        true
    }

    pub fn advance(&mut self, now: u128) {
        #[cfg(target_arch = "wasm32")]
        if let Some(root) = &self.capture {
            let target = root
                .get_attribute("data-film-request")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            if target != self.frame - self.range.start {
                self.seek(self.range.start.saturating_add(target));
            }
            return;
        }
        if let Some((start, first)) = self.playing_from {
            let elapsed = now.saturating_sub(start);
            let frame = first as u128 + elapsed * FPS as u128 / 1000;
            if frame >= self.range.end as u128 {
                self.seek(self.range.end - 1);
            } else {
                self.frame = frame as u32;
            }
        }
    }

    pub fn key(&mut self, key: &str, now: u128) -> bool {
        if self.scrolling || self.controlled() {
            return false;
        }
        match key {
            "ArrowLeft" => self.seek(self.frame.saturating_sub(1)),
            "ArrowRight" => self.seek(self.frame + 1),
            "Home" => self.seek(self.range.start),
            "End" => self.seek(self.range.end - 1),
            " " if self.playing_from.is_some() => self.seek(self.frame),
            " " if self.frame == self.range.end - 1 => return self.replay(now),
            " " => self.playing_from = Some((now, self.frame)),
            _ => return false,
        }
        true
    }
}

impl Default for Playback {
    fn default() -> Self {
        Self::preview("opening", false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_scene_starts_at_zero_and_holds_its_last_frame() {
        let mut previous = 0;
        for (name, range) in SCENES {
            assert_eq!(range.start, previous);
            let mut player = Playback::preview(name, false);
            assert_eq!(player.current_scene(), (name, 0));
            player.replay(0);
            player.advance(60_000);
            assert_eq!(player.current_scene(), (name, range.len() as u32 - 1));
            assert!(!player.ticking());
            player.key("Home", 61_000);
            assert_eq!(player.current_scene(), (name, 0));
            previous = range.end;
        }
    }

    #[test]
    fn play_through_resets_local_time_at_every_cut() {
        let mut player = Playback::preview("", true);
        player.replay(0);
        for (name, range) in SCENES {
            player.advance(u128::from(range.start) * 1000 / u128::from(FPS));
            assert_eq!(player.current_scene(), (name, 0));
            assert!(player.ticking());
        }
        player.advance(60_000);
        assert_eq!(player.current_scene(), ("close", CLOSE.len() as u32 - 1));
        assert!(!player.ticking());
    }

    #[test]
    fn play_through_can_step_back_over_compose_and_replay_from_a_named_scene() {
        let mut player = Playback::preview("compose", true);
        player.replay(0);
        player.advance(25_000);
        assert_eq!(player.current_scene(), ("art", 0));
        player.key("ArrowLeft", 25_000);
        assert_eq!(
            player.current_scene(),
            ("compose", COMPOSE.len() as u32 - 1)
        );
        player.key("ArrowRight", 25_000);
        assert_eq!(player.current_scene(), ("art", 0));
        player.key("End", 25_000);
        assert_eq!(player.current_scene(), ("close", CLOSE.len() as u32 - 1));
        player.replay(30_000);
        assert_eq!(player.current_scene(), ("compose", 0));
    }

    #[test]
    fn public_entries_default_to_scroll_without_changing_local_previews() {
        for path in ["/apps/rust", "/apps/rust/", "/apps/rust/index.html"] {
            assert!(Playback::public_path(path));
        }
        assert!(!Playback::public_path("/"));
        assert!(!Playback::public_path("/apps/rustic"));
    }

    #[test]
    fn scroll_seeks_both_ways_and_clamps_elastic_overscroll() {
        assert_eq!(Playback::chapter_number(-120.), "01  /  06");
        assert_eq!(Playback::chapter_number(SCROLL_TRAVEL + 120.), "06  /  06");
        assert_eq!(Playback::scroll_scene(-120.), ("opening", 0));
        assert_eq!(
            Playback::scroll_scene(SCROLL_TRAVEL + 120.),
            ("close", CLOSE.len() as u32 - 1)
        );
        for (name, range) in SCENES.into_iter().rev() {
            for local in (0..range.len() as u32).rev() {
                let y = f64::from(range.start + local) * PX_PER_FRAME;
                assert_eq!(Playback::scroll_scene(y), (name, local));
            }
        }
    }

    #[test]
    fn scroll_leaves_clicks_and_keys_to_the_stage() {
        let mut player = Playback::preview("compose", true);
        player.scrolling = true;
        player.seek(COMPOSE.start + 740);
        assert!(!player.replay(1));
        for key in [" ", "Home", "End", "ArrowRight", "ArrowLeft"] {
            assert!(!player.key(key, 2));
        }
        assert!(!player.ticking());
        assert_eq!(
            Playback::scroll_scene(player.scroll_start().unwrap()),
            ("compose", 740)
        );
    }

    #[test]
    fn isolated_and_overlapping_ranges_use_the_same_frame() {
        let start = OPENING.end - 30;
        let overlap = start..start + 90;
        let mut preview = Playback::new(overlap.clone());
        preview.replay(300);
        preview.advance(550);
        assert_eq!(
            Playback::local_frame(preview.frame, overlap.clone()),
            Some(15)
        );
        assert_eq!(
            Playback::local_frame(preview.frame, OPENING),
            Some(start + 15)
        );
        preview.seek(OPENING.end);
        assert_eq!(Playback::local_frame(preview.frame, OPENING), None);
        assert_eq!(
            Playback::local_frame(preview.frame, overlap.clone()),
            Some(30)
        );
        preview.seek(0);
        assert_eq!(Playback::local_frame(preview.frame, overlap), Some(0));
        assert!(!preview.ticking());
    }

    #[test]
    fn no_drift_when_preview_misses_ticks() {
        let mut p = Playback::start(100);
        for (time, frame) in [
            (116, 0),
            (117, 1),
            (1100, 60),
            (2500, 144),
            (3150, 183),
            (3600, 209),
        ] {
            p.advance(time);
            assert_eq!(p.frame, frame);
        }
        p.key(" ", 3700);
        p.advance(3800);
        assert_eq!(p.frame, 6);
    }

    #[test]
    fn seek_pauses_and_resumes_from_exact_frame() {
        let mut p = Playback::start(0);
        p.key("ArrowLeft", 0);
        assert_eq!(p.frame, 0);
        p.key("End", 0);
        p.key("ArrowRight", 0);
        assert_eq!(p.frame, OPENING.end - 1);
        p.key("ArrowLeft", 0);
        p.advance(4000);
        assert_eq!(p.frame, OPENING.end - 2);
        p.key("Home", 4000);
        p.key("ArrowRight", 4000);
        p.key(" ", 4100);
        p.advance(4600);
        assert_eq!(p.frame, 31);
    }
}
