use pax_runtime::engine::layer_tiling::ScrollerTilingPolicy;
use pax_runtime::engine::surface_work::LoaderRepaint;
use std::{cell::Cell, rc::Rc};
use wasm_bindgen::JsValue;
use web_sys::Window;

// Shared by the plan exporter and renderer. Discovering a device limit changes
// the plan contract once, rather than making JS repeatedly repair valid sizes.
#[derive(Clone)]
pub(crate) struct WebSurfacePolicy {
    pub(crate) browser: BrowserSurfacePolicy,
    backend_limit: Rc<Cell<u32>>,
    revision: Rc<Cell<u32>>,
}

impl WebSurfacePolicy {
    pub(crate) fn new(browser: BrowserSurfacePolicy) -> Self {
        Self {
            browser,
            backend_limit: Rc::new(Cell::new(u32::MAX)),
            revision: Rc::new(Cell::new(0)),
        }
    }

    pub(crate) fn observe_backend_limit(&self, limit: u32) {
        let limit = limit.max(1).min(self.backend_limit.get());
        if limit != self.backend_limit.replace(limit) {
            self.revision.set(self.revision.get().wrapping_add(1));
        }
    }

    pub(crate) fn revision(&self) -> u32 {
        self.revision.get()
    }

    pub(crate) fn prepared_tiling_policy(
        &self,
        layer: usize,
        mut policy: ScrollerTilingPolicy,
    ) -> ScrollerTilingPolicy {
        if self.browser.use_cpu_fallback() {
            return policy;
        }
        // A shallow or narrow WebGPU tile can span the host viewport at the
        // same density and pixel budget as a square. Device limits still bind.
        let limit = f64::from(self.max_surface_dimension(layer));
        let target = policy.target_tile_backing_dimension;
        let area = policy.max_tile_backing_area.get_or_insert(target * target);
        // Bound a 4x MSAA color and stencil pair to 64 MiB on iPad.
        // Keep the device scale and the visible surface count policy.
        if layer > 0 && self.browser.ipad_safari_webgpu() {
            *area = area.min(MOBILE_TILE_PIXELS);
        }
        for axis in [
            &mut policy.max_tile_backing_width,
            &mut policy.max_tile_backing_height,
        ] {
            *axis = Some(axis.unwrap_or(limit).min(limit));
        }
        policy
    }

    pub(crate) fn max_surface_dimension(&self, layer: usize) -> u32 {
        self.browser
            .effective_max_surface_dimension(layer, self.backend_limit.get())
    }
}

const NESTED_SURFACE_DIMENSION_CAP: u32 = 2048;
// Smaller preparation units bound backing and effect work without resampling
// visible mobile content. The independent per-axis cap still applies.
const MOBILE_TILE_PIXELS: f64 = crate::surface_scheduling::MOBILE_TILE_PIXELS as f64;
const CPU_TARGET_TILE_BACKING_DIMENSION: f64 = 2048.0;
const CPU_TOTAL_CANVAS_BUDGET: usize = 56;
const CPU_PREWARM_VIEWPORT_PAD_X_MULTIPLIER: f64 = 2.0;
const CPU_PREWARM_VIEWPORT_PAD_Y_MULTIPLIER: f64 = 6.0;
const CPU_PREWARM_VIEWPORT_PAD_MIN_X: f64 = 1024.0;
const CPU_PREWARM_VIEWPORT_PAD_MIN_Y: f64 = 4096.0;
const WEB_TILE_OVERSCAN_COLUMNS: i32 = 0;
const WEB_TILE_OVERSCAN_ROWS: i32 = 0;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BrowserSurfacePolicy {
    use_cpu_fallback: bool,
    surface_dimension_cap: Option<u32>,
    ios_webkit: bool,
    phone_webkit: bool,
    desktop_chrome: bool,
    desktop_firefox: bool,
    mac_safari: bool,
    ipad_safari: bool,
    iphone_safari: bool,
}

impl BrowserSurfacePolicy {
    pub(crate) fn detect(window: &Window) -> Self {
        let user_agent = window.navigator().user_agent().unwrap_or_default();
        let webgpu_available =
            js_sys::Reflect::has(window.navigator().as_ref(), &JsValue::from_str("gpu"))
                .unwrap_or(false);
        Self::for_navigator(
            &user_agent,
            window.navigator().max_touch_points(),
            webgpu_available,
        )
    }

    fn for_navigator(user_agent: &str, touch_points: i32, webgpu_available: bool) -> Self {
        let ipad = user_agent.contains("iPad") || desktop_mode_ipad(user_agent, touch_points);
        let isi_os = user_agent.contains("iPhone") || ipad || user_agent.contains("iPod");
        let ios_webkit = isi_os
            && user_agent.contains("AppleWebKit")
            && !user_agent.contains("CriOS")
            && !user_agent.contains("FxiOS")
            && !user_agent.contains("EdgiOS")
            && !user_agent.contains("Chrome/")
            && !user_agent.contains("Chromium/");
        // Keep the tested nested backing limit independent of the renderer;
        // Safari can advertise a larger device limit than its surfaces sustain.
        let surface_dimension_cap = ios_webkit.then_some(NESTED_SURFACE_DIMENSION_CAP);
        Self {
            use_cpu_fallback: !webgpu_available,
            surface_dimension_cap,
            ios_webkit,
            phone_webkit: ios_webkit && !ipad,
            desktop_chrome: !isi_os
                && user_agent.contains("Chrome/")
                && !["Android", "Mobile", "Edg/", "OPR/"]
                    .iter()
                    .any(|ua| user_agent.contains(ua)),
            desktop_firefox: !isi_os
                && user_agent.contains("Firefox/")
                && !["Android", "Mobile", "Tablet"]
                    .iter()
                    .any(|ua| user_agent.contains(ua)),
            iphone_safari: ios_webkit
                && user_agent.contains("iPhone")
                && user_agent.contains("Version/")
                && user_agent.contains("Safari/"),
            ipad_safari: ios_webkit && ipad && user_agent.contains("Safari/"),
            mac_safari: !isi_os
                && ["Macintosh", "AppleWebKit/", "Version/", "Safari/"]
                    .iter()
                    .all(|token| user_agent.contains(token))
                && !["Chrome/", "Chromium/", "Edg/", "OPR/", "Mobile/"]
                    .iter()
                    .any(|token| user_agent.contains(token)),
        }
    }

    pub(crate) fn select_cpu(&mut self, cpu: bool) {
        self.use_cpu_fallback = cpu;
        self.surface_dimension_cap =
            (cpu || self.ios_webkit).then_some(NESTED_SURFACE_DIMENSION_CAP);
    }

    pub(crate) fn use_cpu_fallback(self) -> bool {
        self.use_cpu_fallback
    }

    pub(crate) fn allow_multisampling(self) -> bool {
        !self.phone_webkit
    }

    // The extra color-only pipeline pays off on these WebGPU paths. Keep
    // sampling quality independent of when an attachment is allocated.
    pub(crate) fn reduce_attachment_memory(self) -> bool {
        self.ipad_safari_webgpu()
            || self.iphone_safari_webgpu()
            || self.mac_safari_webgpu()
            || self.desktop_chrome_webgpu()
    }

    pub(crate) fn share_scroller_samples(self) -> bool {
        self.desktop_scroll_webgpu()
            || self.mac_safari_webgpu()
            || self.ipad_safari_webgpu()
            || self.iphone_safari_webgpu()
    }

    // A narrow viewport can repair one cleared tile within the existing
    // hold. On iPad keep room for the remainder of a wider row.
    pub(crate) fn initial_row_repaint_pixels(self) -> Option<u64> {
        if self.ipad_safari_webgpu() {
            Some(super::TABLET_PREPARATION_PIXELS)
        } else if self.iphone_safari_webgpu()
            || self.mac_safari_webgpu()
            || self.desktop_scroll_webgpu()
        {
            Some(MOBILE_TILE_PIXELS as u64)
        } else {
            None
        }
    }

    pub(crate) fn initial_row_repaint_limit(self) -> u8 {
        if self.desktop_chrome_webgpu() {
            2
        } else if self.desktop_firefox_webgpu() {
            3
        } else {
            1
        }
    }

    pub(crate) fn prepare_loader_shaders(self) -> bool {
        self.mac_safari_webgpu() || self.iphone_safari_webgpu()
    }

    // Only the explicit pre-exit hold uses these grants. A larger iPhone
    // batch can finish a group of mounts before the next hero repaint.
    pub(crate) fn loader_mount_grant_ms(self) -> f64 {
        if self.desktop_chrome_webgpu() {
            40.
        } else if self.iphone_safari_webgpu() {
            28.
        } else {
            super::DEFAULT_LOADER_GRANT_MS
        }
    }

    pub(crate) fn loader_repaint(self) -> LoaderRepaint {
        if self.desktop_chrome_webgpu() {
            LoaderRepaint::Any
        } else if self.mac_safari_webgpu() {
            LoaderRepaint::OffscreenLead
        } else {
            LoaderRepaint::Disabled
        }
    }

    pub(crate) fn capture_scratch_reuse_threshold(self) -> Option<u64> {
        // At 4x MSAA each color or stencil attachment here costs at least 8 MiB.
        self.ipad_safari_webgpu().then_some(512 * 1024)
    }

    pub(crate) fn idle_surface_scratch_budget(self) -> Option<u64> {
        if self.use_cpu_fallback {
            None
        } else if self.ios_webkit && !self.phone_webkit {
            Some(512 * 1024 * 1024)
        } else {
            self.reclaim_scroller_scratch().then_some(256 * 1024 * 1024)
        }
    }

    pub(crate) fn reclaim_scroller_scratch(self) -> bool {
        self.desktop_scroll_webgpu()
    }

    pub(crate) fn desktop_firefox_webgpu(self) -> bool {
        self.desktop_firefox && !self.use_cpu_fallback
    }

    pub(crate) fn desktop_chrome_webgpu(self) -> bool {
        self.desktop_chrome && !self.use_cpu_fallback
    }

    pub(crate) fn desktop_scroll_webgpu(self) -> bool {
        (self.desktop_chrome || self.desktop_firefox) && !self.use_cpu_fallback
    }

    pub(crate) fn prefer_hover_dwell(self) -> bool {
        self.desktop_firefox && !self.use_cpu_fallback
    }

    pub(crate) fn defer_sideways_startup(self) -> bool {
        self.desktop_firefox && !self.use_cpu_fallback
    }

    // A dirty layer also gets a rendering turn. Keep desktop redraws while
    // avoiding duplicate snapshots of complete images on iPad.
    pub(crate) fn reuse_cached_image_drawings(self) -> bool {
        self.ipad_safari && !self.use_cpu_fallback
    }

    pub(crate) fn allow_publication_boundary(self, gpu_copy: bool, promoted_bitmap: bool) -> bool {
        !self.use_cpu_fallback
            && (self.desktop_chrome
                || (gpu_copy && self.desktop_firefox)
                || (!gpu_copy && promoted_bitmap && (self.iphone_safari || self.ipad_safari)))
    }

    // The DOM tracks inherited affine scroll offsets and stacks isolated
    // layers within each scroller. A newly mounted sibling can keep the
    // other scrollers' first draws on their existing layers.
    pub(crate) fn local_scroller_layers(self) -> bool {
        self.desktop_scroll_webgpu() || self.mac_safari_webgpu()
    }

    // Mobile Safari shares the isolated stacking contexts but keeps WebKit's
    // presentation measurements for projected and page-delegated scrollers.
    pub(crate) fn retain_startup_layers(self) -> bool {
        self.local_scroller_layers()
            || ((self.ipad_safari || self.iphone_safari) && !self.use_cpu_fallback)
    }

    pub(crate) fn mac_safari_webgpu(self) -> bool {
        self.mac_safari && !self.use_cpu_fallback
    }

    pub(crate) fn ipad_safari_webgpu(self) -> bool {
        self.ipad_safari && !self.use_cpu_fallback
    }

    pub(crate) fn prefer_canvas_snapshots(self) -> bool {
        !self.use_cpu_fallback && (self.mac_safari || self.ipad_safari || self.iphone_safari)
    }

    pub(crate) fn batch_canvas_repaints(self) -> bool {
        self.mac_safari_webgpu() || self.ipad_safari_webgpu()
    }

    pub(crate) fn reuse_canvas_sources(self) -> bool {
        self.iphone_safari_webgpu() || self.ipad_safari_webgpu()
    }

    pub(crate) fn iphone_safari_webgpu(self) -> bool {
        self.iphone_safari && self.limit_speculation()
    }

    pub(crate) fn limit_speculation(self) -> bool {
        self.phone_webkit && !self.use_cpu_fallback
    }

    pub(crate) fn effective_max_surface_dimension(self, layer: usize, backend_limit: u32) -> u32 {
        if layer == 0 {
            return backend_limit;
        }
        self.surface_dimension_cap
            .map(|cap| cap.min(backend_limit))
            .unwrap_or(backend_limit)
    }

    pub(crate) fn defer_transient_root_host_surfaces(self, layer: usize) -> bool {
        // A GPU dimension limit isn't a reason to skip an otherwise drawable host.
        self.use_cpu_fallback && self.surface_dimension_cap.is_some() && layer > 0
    }

    pub(crate) fn scroller_tiling_policy(self) -> ScrollerTilingPolicy {
        let mut policy = ScrollerTilingPolicy::default();
        policy.tile_overscan_columns = WEB_TILE_OVERSCAN_COLUMNS;
        policy.tile_overscan_rows = WEB_TILE_OVERSCAN_ROWS;
        // Bound each preparation unit to roughly one viewport on either backend.
        // The shared planner still enforces backing-dimension and canvas limits.
        policy.target_tile_viewports = Some(1.0);
        if self.use_cpu_fallback {
            // Vello CPU replays dirty draws into browser canvases. Spend more canvas memory on
            // warm runway so fast scrolls are less likely to expose tiles before replay catches up.
            policy.target_tile_backing_dimension = CPU_TARGET_TILE_BACKING_DIMENSION;
            policy.prewarm_viewport_pad_x_multiplier = CPU_PREWARM_VIEWPORT_PAD_X_MULTIPLIER;
            policy.prewarm_viewport_pad_y_multiplier = CPU_PREWARM_VIEWPORT_PAD_Y_MULTIPLIER;
            policy.prewarm_viewport_pad_min_x = CPU_PREWARM_VIEWPORT_PAD_MIN_X;
            policy.prewarm_viewport_pad_min_y = CPU_PREWARM_VIEWPORT_PAD_MIN_Y;
            policy.max_surfaces_per_layer = Some(CPU_TOTAL_CANVAS_BUDGET);
        }
        if self.ios_webkit {
            // Keep Safari's fixed browser-surface budget explicit at the planner boundary. The JS
            // canvas pool still enforces the page-wide cap, but the engine should not request a
            // per-layer surface set that the chassis can never materialize.
            let surface_dimension_cap = self
                .surface_dimension_cap
                .unwrap_or(NESTED_SURFACE_DIMENSION_CAP);
            policy.max_tile_backing_width = Some(surface_dimension_cap as f64);
            policy.max_tile_backing_height = Some(surface_dimension_cap as f64);
            policy.max_tile_backing_area = Some((surface_dimension_cap as f64).powi(2));
            if self.limit_speculation() {
                policy.max_tile_backing_area = Some(MOBILE_TILE_PIXELS);
            }
        }
        policy
    }
}

pub(crate) fn desktop_mode_ipad(user_agent: &str, touch_points: i32) -> bool {
    // iPadOS desktop browsing identifies as Macintosh, but unlike a Mac
    // it exposes multiple direct touch contacts (not trackpad gestures).
    user_agent.contains("Macintosh") && touch_points > 1
}

#[cfg(test)]
mod tests {
    use super::*;

    const IOS_SAFARI_USER_AGENT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Version/18.0 Mobile/15E148 Safari/604.1";
    const DESKTOP_USER_AGENT: &str =
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/140.0 Safari/537.36";

    #[test]
    fn cached_drawings_are_reused_only_on_validated_webgpu_paths() {
        let safari = "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, touch, reuse) in [
            (DESKTOP_USER_AGENT, 0, false),
            (
                "Mozilla/5.0 (Macintosh) Gecko/20100101 Firefox/161.0",
                0,
                false,
            ),
            (safari, 0, false),
            (safari, 5, true),
            (IOS_SAFARI_USER_AGENT, 5, false),
        ] {
            let check = |gpu| {
                BrowserSurfacePolicy::for_navigator(ua, touch, gpu).reuse_cached_image_drawings()
            };
            assert_eq!(check(true), reuse, "{ua} touch={touch}");
            assert!(!check(false));
        }
    }

    #[test]
    fn hover_dwell_and_iphone_scheduling_use_the_selected_renderer() {
        let safari = "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, touch, dwell, reserve) in [
            (
                "Mozilla/5.0 (Macintosh) Gecko/20100101 Firefox/161.0",
                0,
                true,
                false,
            ),
            (
                "Mozilla/5.0 (Android; Mobile) Firefox/161.0",
                5,
                false,
                false,
            ),
            (DESKTOP_USER_AGENT, 0, false, false),
            (safari, 0, false, false),
            (safari, 5, false, false),
            (IOS_SAFARI_USER_AGENT, 5, false, true),
            (
                "Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 Mobile/15E148",
                5,
                false,
                false,
            ),
        ] {
            let mut browser = BrowserSurfacePolicy::for_navigator(ua, touch, true);
            assert_eq!(browser.prefer_hover_dwell(), dwell, "{ua}");
            assert_eq!(browser.iphone_safari_webgpu(), reserve, "{ua}");
            browser.select_cpu(true);
            assert!(!browser.prefer_hover_dwell());
            assert!(!browser.iphone_safari_webgpu());
        }
    }

    #[test]
    fn repaint_batching_is_independent_of_source_recycling() {
        let safari = "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, touch, batch, recycle) in [
            (safari, 0, true, false),
            (safari, 5, true, true),
            (IOS_SAFARI_USER_AGENT, 5, false, true),
            (DESKTOP_USER_AGENT, 0, false, false),
            ("Firefox/161.0", 0, false, false),
        ] {
            let mut browser = BrowserSurfacePolicy::for_navigator(ua, touch, true);
            assert_eq!(browser.batch_canvas_repaints(), batch);
            assert_eq!(browser.reuse_canvas_sources(), recycle);
            browser.select_cpu(true);
            assert!(!browser.batch_canvas_repaints());
        }
    }

    #[test]
    fn mobile_safari_checks_first_publication_only_for_a_promoted_canvas_snapshot() {
        let safari = "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, touch, eligible) in [
            (safari, 0, false),
            (safari, 5, true),
            ("Mozilla/5.0 (iPad) AppleWebKit/605.1.15 Version/26.6 Mobile/15E148 Safari/605.1.15", 5, true),
            (IOS_SAFARI_USER_AGENT, 5, true),
            ("Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 Mobile/15E148", 5, false),
            ("Mozilla/5.0 (Android; Mobile) Firefox/161.0", 5, false),
        ] {
            let mut browser = BrowserSurfacePolicy::for_navigator(ua, touch, true);
            assert_eq!(browser.allow_publication_boundary(false, true), eligible, "{ua}");
            assert!(!browser.allow_publication_boundary(false, false));
            assert!(!browser.allow_publication_boundary(true, true));
            browser.select_cpu(true);
            assert!(!browser.allow_publication_boundary(false, true));
        }
    }

    #[test]
    fn prepared_tile_axes_follow_the_gpu_while_keeping_the_existing_pixel_budget() {
        for (ua, gpu, axis, pixels) in [
            (
                DESKTOP_USER_AGENT,
                true,
                Some(8192.0),
                Some(2496.0 * 2496.0),
            ),
            (
                IOS_SAFARI_USER_AGENT,
                true,
                Some(2048.0),
                Some(MOBILE_TILE_PIXELS),
            ),
            (DESKTOP_USER_AGENT, false, None, None),
        ] {
            let host = WebSurfacePolicy::new(BrowserSurfacePolicy::for_navigator(ua, 0, gpu));
            let original = host.browser.scroller_tiling_policy();
            host.observe_backend_limit(8192);
            let policy = host.prepared_tiling_policy(3, original);
            assert_eq!(policy.max_tile_backing_width, axis);
            assert_eq!(policy.max_tile_backing_height, axis);
            assert_eq!(policy.max_tile_backing_area, pixels);
            if gpu {
                host.observe_backend_limit(1024);
                let policy = host.prepared_tiling_policy(3, original);
                assert_eq!(policy.max_tile_backing_width, Some(1024.0));
                assert_eq!(policy.max_tile_backing_height, Some(1024.0));
                assert_eq!(policy.max_tile_backing_area, pixels);
            }
        }
    }

    #[test]
    fn discovered_limits_invalidate_shared_plan_policy_once() {
        let policy = WebSurfacePolicy::new(BrowserSurfacePolicy::default());
        let renderer = policy.clone();
        assert_eq!(policy.revision(), 0);
        renderer.observe_backend_limit(8192);
        assert_eq!(policy.max_surface_dimension(1), 8192);
        assert_eq!(policy.revision(), 1);
        renderer.observe_backend_limit(8192);
        renderer.observe_backend_limit(16384);
        assert_eq!(policy.revision(), 1);
        renderer.observe_backend_limit(2048);
        assert_eq!(policy.max_surface_dimension(1), 2048);
        assert_eq!(policy.revision(), 2);
    }

    #[test]
    fn initial_row_grant_waits_for_draw_and_keeps_the_end_of_the_hold_free() {
        use crate::{LoaderBinding, LoaderRepaintWindow};
        use pax_runtime::engine::surface_work::RenderWorkReport;
        use std::time::Duration;
        let mut window = LoaderRepaintWindow {
            began: web_time::Instant::now(),
            duration_ms: 450.,
            max_pixels: 2048,
            binding: LoaderBinding::AwaitingDraw,
            exiting: false,
        };
        let began = window.began;
        let at = |ms| began + Duration::from_millis(ms);
        assert!(window.grant(at(310), false).is_none());
        let draw = RenderWorkReport {
            ordinary_drawn_layers: 1,
            visible_pending: true,
            ..Default::default()
        };
        let drain = RenderWorkReport::default();
        window.observe_draw(&draw);
        assert!(window.grant(at(310), false).is_none());
        window.observe_draw(&drain);
        assert!(window.grant(at(310), false).is_some());

        // A new decode between drawing and drain invalidates that progress.
        window.binding = LoaderBinding::AwaitingDraw;
        window.observe_draw(&draw);
        window.binding = LoaderBinding::AwaitingDraw;
        window.observe_draw(&drain);
        assert!(window.grant(at(310), false).is_none());
        window.observe_draw(&RenderWorkReport {
            atomic_fallbacks: 1,
            ..Default::default()
        });
        assert!(window.latest_start_ms(at(149), true).is_none());
        assert!(window.latest_start_ms(at(150), true).is_some());
        assert!(window.latest_start_ms(at(435), true).is_none());
        assert_eq!(
            window.grant(at(150), true),
            Some(LoaderRepaint::InitialRow {
                max_pixels: 2048,
                latest_start_ms: 285,
                fallback_to_any: true,
            })
        );
        assert!(window.grant(at(299), false).is_none());
        assert_eq!(
            window.grant(at(310), false),
            Some(LoaderRepaint::InitialRow {
                max_pixels: 2048,
                latest_start_ms: 125,
                fallback_to_any: false,
            })
        );
        assert!(window.grant(at(435), false).is_none());
        window.exiting = true;
        assert!(window.grant(at(310), false).is_none());
        assert!(window.grant(at(460), false).is_none());
    }

    #[test]
    fn tablet_can_finish_an_unspent_row_at_exit_after_decoding_settles() {
        use crate::{LoaderBinding, LoaderRepaintWindow};
        use pax_runtime::engine::surface_work::RenderWorkReport;
        use std::time::Duration;

        let mut window = LoaderRepaintWindow {
            began: web_time::Instant::now(),
            duration_ms: 440.,
            max_pixels: crate::TABLET_PREPARATION_PIXELS,
            binding: LoaderBinding::AwaitingDraw,
            exiting: false,
        };
        let now = window.began + Duration::from_millis(380);
        assert!(window.grant(now, false).is_none());
        assert!(!window.allows_exit_clear_repair());
        window.exiting = true;
        assert!(!window.allows_exit_clear_repair());
        window.observe_draw(&RenderWorkReport {
            ordinary_drawn_layers: 1,
            visible_pending: true,
            ..Default::default()
        });
        assert!(!window.allows_exit_clear_repair());
        window.observe_draw(&RenderWorkReport::default());
        assert!(window.allows_exit_clear_repair());
        // The expired hold must not grant an extra ordinary draw.
        assert!(window.grant(now, false).is_none());
        window.binding = LoaderBinding::AwaitingDraw;
        assert!(!window.allows_exit_clear_repair());
    }

    #[test]
    fn initial_row_repaint_is_bounded_on_selected_gpu_paths() {
        let safari = "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, touch, limit, rows) in [
            (safari, 0, Some(2_097_152), 1),
            (safari, 5, Some(3_145_728), 1),
            (IOS_SAFARI_USER_AGENT, 5, Some(2_097_152), 1),
            (DESKTOP_USER_AGENT, 0, Some(2_097_152), 2),
            ("Firefox/130", 0, Some(2_097_152), 3),
        ] {
            let mut browser = BrowserSurfacePolicy::for_navigator(ua, touch, true);
            assert_eq!(browser.initial_row_repaint_pixels(), limit);
            assert_eq!(browser.initial_row_repaint_limit(), rows);
            browser.select_cpu(true);
            assert_eq!(browser.initial_row_repaint_pixels(), None);
            assert_eq!(browser.initial_row_repaint_limit(), 1);
        }
    }

    #[test]
    fn loader_shader_preparation_follows_the_gpu_backend() {
        let safari = "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, touch, expected) in [
            (safari, 0, true),
            (safari, 5, false),
            (IOS_SAFARI_USER_AGENT, 5, true),
            (DESKTOP_USER_AGENT, 0, false),
            ("Firefox/130", 0, false),
        ] {
            let mut browser = BrowserSurfacePolicy::for_navigator(ua, touch, true);
            assert_eq!(browser.prepare_loader_shaders(), expected, "{ua}");
            browser.select_cpu(true);
            assert!(!browser.prepare_loader_shaders());
        }
    }

    #[test]
    fn pre_exit_mount_grants_follow_the_selected_renderer() {
        let safari = "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, touch, expected) in [
            (IOS_SAFARI_USER_AGENT, 5, 28.),
            (DESKTOP_USER_AGENT, 0, 40.),
            (safari, 0, 15.),
            (safari, 5, 15.),
            (
                "Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 Mobile/15E148",
                5,
                15.,
            ),
            ("Firefox/130", 0, 15.),
        ] {
            let mut browser = BrowserSurfacePolicy::for_navigator(ua, touch, true);
            assert_eq!(browser.loader_mount_grant_ms(), expected, "{ua}");
            browser.select_cpu(true);
            assert_eq!(browser.loader_mount_grant_ms(), 15., "{ua}");
        }
    }

    #[test]
    fn only_mac_safari_gpu_promotes_offscreen_leads_during_loading() {
        use LoaderRepaint::*;
        let safari = "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, touch, expected) in [
            (safari, 0, OffscreenLead),
            (safari, 5, Disabled),
            (IOS_SAFARI_USER_AGENT, 5, Disabled),
            (DESKTOP_USER_AGENT, 0, Any),
            ("Firefox/130", 0, Disabled),
            ("", 0, Disabled),
        ] {
            let mut browser = BrowserSurfacePolicy::for_navigator(ua, touch, true);
            assert_eq!(browser.loader_repaint(), expected);
            assert_eq!(browser.mac_safari_webgpu(), expected == OffscreenLead);
            browser.select_cpu(true);
            assert_eq!(browser.loader_repaint(), Disabled);
            assert!(!browser.mac_safari_webgpu());
        }
    }

    #[test]
    fn desktop_browsers_reclaim_scroll_scratch_only_on_gpu() {
        let chrome = BrowserSurfacePolicy::for_navigator(DESKTOP_USER_AGENT, 0, true);
        assert!(chrome.desktop_chrome_webgpu());
        assert!(chrome.reduce_attachment_memory());
        assert!(chrome.desktop_scroll_webgpu());
        assert_eq!(chrome.capture_scratch_reuse_threshold(), None);
        assert!(chrome.allow_publication_boundary(false, false));
        assert_eq!(
            chrome.idle_surface_scratch_budget(),
            Some(256 * 1024 * 1024)
        );
        for (ua, gpu) in [
            (DESKTOP_USER_AGENT.to_owned(), false),
            (format!("{DESKTOP_USER_AGENT} Edg/140"), true),
            (format!("{DESKTOP_USER_AGENT} Android"), true),
            ("Firefox/130".to_owned(), false),
            ("Mobile Firefox/130".to_owned(), true),
            (
                "Macintosh AppleWebKit/605.1.15 Safari/605.1.15".to_owned(),
                true,
            ),
        ] {
            let other = BrowserSurfacePolicy::for_navigator(&ua, 0, gpu);
            assert!(!other.desktop_chrome_webgpu());
            assert!(!other.desktop_scroll_webgpu());
            assert!(!other.allow_publication_boundary(true, false));
            assert_eq!(other.idle_surface_scratch_budget(), None);
        }
        let firefox = BrowserSurfacePolicy::for_navigator("Firefox/130", 0, true);
        assert!(!firefox.desktop_chrome_webgpu());
        assert!(!firefox.reduce_attachment_memory());
        assert!(firefox.desktop_scroll_webgpu());
        assert!(firefox.allow_publication_boundary(true, false));
        assert!(!firefox.allow_publication_boundary(false, false));
        assert_eq!(
            firefox.idle_surface_scratch_budget(),
            Some(256 * 1024 * 1024)
        );
    }

    #[test]
    fn startup_layer_reuse_requires_a_supported_desktop_gpu_host() {
        const FIREFOX: &str = "Mozilla/5.0 (Macintosh) Gecko/20100101 Firefox/161.0";
        const SAFARI: &str =
            "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Version/26.6 Safari/605.1.15";
        for (ua, canvas, defer_sideways) in [
            (DESKTOP_USER_AGENT, false, false),
            (FIREFOX, false, true),
            (SAFARI, true, false),
        ] {
            let mut policy = BrowserSurfacePolicy::for_navigator(ua, 0, true);
            assert!(policy.local_scroller_layers());
            assert!(policy.retain_startup_layers());
            assert_eq!(policy.prefer_canvas_snapshots(), canvas);
            assert_eq!(policy.reduce_attachment_memory(), ua != FIREFOX);
            assert!(policy.share_scroller_samples());
            assert_eq!(policy.defer_sideways_startup(), defer_sideways);
            policy.select_cpu(true);
            assert!(!policy.defer_sideways_startup());
            assert!(!policy.local_scroller_layers());
            assert!(!policy.retain_startup_layers());
            assert!(!policy.prefer_canvas_snapshots());
            assert!(!policy.reduce_attachment_memory());
            assert!(!policy.share_scroller_samples());
        }
        for ua in [
            "Android Firefox/130",
            "Mobile Firefox/130",
            "Tablet Firefox/130",
            "iPhone FxiOS/130",
            "iPad Firefox/130",
            "AppleWebKit/605.1.15 Safari/605.1.15",
            "Macintosh AppleWebKit/605.1.15 Version/26.6 Mobile/15E148 Safari/605.1.15",
            "Macintosh AppleWebKit/605.1.15 Version/26.6 Chromium/143 Safari/605.1.15",
            "Chrome/140 Edg/140",
        ] {
            assert!(!BrowserSurfacePolicy::for_navigator(ua, 0, true).local_scroller_layers());
        }
    }

    #[test]
    fn desktop_webgpu_uses_gpu_policy() {
        let policy = BrowserSurfacePolicy::for_navigator(DESKTOP_USER_AGENT, 0, true);

        assert!(!policy.use_cpu_fallback());
        assert_eq!(policy.surface_dimension_cap, None);
        assert_eq!(policy.scroller_tiling_policy().max_surfaces_per_layer, None);
        assert_eq!(
            policy.scroller_tiling_policy().target_tile_viewports,
            Some(1.0)
        );
    }

    #[test]
    fn failed_or_forced_gpu_uses_cpu_surface_budget() {
        let mut browser = BrowserSurfacePolicy::for_navigator(DESKTOP_USER_AGENT, 0, true);
        browser.select_cpu(true);
        assert!(browser.use_cpu_fallback());
        assert_eq!(
            browser.scroller_tiling_policy().max_surfaces_per_layer,
            Some(CPU_TOTAL_CANVAS_BUDGET)
        );
        assert_eq!(browser.effective_max_surface_dimension(1, 8192), 2048);
    }

    #[test]
    fn no_webgpu_uses_cpu_policy() {
        let policy = BrowserSurfacePolicy::for_navigator(DESKTOP_USER_AGENT, 0, false);

        assert!(policy.use_cpu_fallback());
        assert_eq!(
            policy.scroller_tiling_policy().target_tile_viewports,
            Some(1.0)
        );
        assert_eq!(policy.surface_dimension_cap, None);
        assert_eq!(
            policy.scroller_tiling_policy().max_surfaces_per_layer,
            Some(CPU_TOTAL_CANVAS_BUDGET)
        );
    }

    #[test]
    fn iphone_webgpu_limits_tile_area_and_speculation_at_display_density() {
        let policy = BrowserSurfacePolicy::for_navigator(IOS_SAFARI_USER_AGENT, 5, true);
        let tiling = policy.scroller_tiling_policy();

        assert!(!policy.use_cpu_fallback());
        assert!(!policy.defer_transient_root_host_surfaces(1));
        assert!(!policy.allow_multisampling());
        assert!(policy.reduce_attachment_memory());
        assert_eq!(policy.idle_surface_scratch_budget(), None);
        assert!(policy.limit_speculation());
        assert!(policy.retain_startup_layers());
        assert!(!policy.local_scroller_layers());
        assert!(policy.prefer_canvas_snapshots());
        assert!(
            !BrowserSurfacePolicy::for_navigator(IOS_SAFARI_USER_AGENT, 5, false)
                .prefer_canvas_snapshots()
        );
        assert!(!policy.reuse_cached_image_drawings());
        assert_eq!(
            policy.effective_max_surface_dimension(1, u32::MAX),
            NESTED_SURFACE_DIMENSION_CAP
        );
        assert_eq!(tiling.max_tile_backing_area, Some(MOBILE_TILE_PIXELS));
        assert_eq!(tiling.max_surfaces_per_layer, None);
        for mut cpu in [
            policy,
            BrowserSurfacePolicy::for_navigator(IOS_SAFARI_USER_AGENT, 5, false),
        ] {
            cpu.select_cpu(true);
            assert!(!cpu.limit_speculation());
            assert!(!cpu.retain_startup_layers());
            assert!(cpu.defer_transient_root_host_surfaces(1));
            assert_eq!(
                cpu.scroller_tiling_policy().max_surfaces_per_layer,
                Some(CPU_TOTAL_CANVAS_BUDGET)
            );
        }
    }

    #[test]
    fn requiring_gpu_keeps_ios_nested_backings_bounded_without_cpu_prewarming() {
        let mut browser = BrowserSurfacePolicy::for_navigator(IOS_SAFARI_USER_AGENT, 5, true);
        browser.select_cpu(false);
        assert!(!browser.use_cpu_fallback());
        assert!(!browser.defer_transient_root_host_surfaces(1));
        assert_eq!(browser.effective_max_surface_dimension(0, 8192), 8192);
        assert_eq!(browser.effective_max_surface_dimension(1, 8192), 2048);
        assert_eq!(browser.effective_max_surface_dimension(1, 1024), 1024);
        assert_eq!(
            browser.scroller_tiling_policy().max_tile_backing_width,
            Some(2048.0)
        );
        assert_eq!(
            browser.scroller_tiling_policy().max_surfaces_per_layer,
            None
        );
    }

    #[test]
    fn embedded_and_third_party_ios_browsers_keep_their_snapshot_and_layer_paths() {
        for ua in [
            "Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 Mobile/15E148",
            "Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 FxiOS/162.0 Mobile/15E148 Safari/605",
            "Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 CriOS/158 Version/27.2 Mobile/15E148 Safari/605",
            "Mozilla/5.0 (iPad) AppleWebKit/605.1.15 Mobile/15E148",
            "Mozilla/5.0 (iPad) AppleWebKit/605.1.15 FxiOS/130 Mobile/15E148 Safari/605.1",
            "Mozilla/5.0 (iPad) AppleWebKit/605.1.15 CriOS/130 Mobile/15E148 Safari/605.1",
            "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 Mobile/15E148",
        ] {
            let policy = BrowserSurfacePolicy::for_navigator(ua, 5, true);
            assert!(!policy.retain_startup_layers());
            assert!(!policy.prefer_canvas_snapshots());
        }
    }

    #[test]
    fn ipad_safari_keeps_its_nested_budget_in_either_browsing_mode() {
        const DESKTOP: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/26.6.1 Safari/605.1.15";
        const MOBILE: &str = "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148 Safari/604.1";
        for ua in [DESKTOP, MOBILE] {
            let gpu = BrowserSurfacePolicy::for_navigator(ua, 5, true);
            assert!(!gpu.use_cpu_fallback());
            assert!(!gpu.local_scroller_layers());
            assert!(gpu.retain_startup_layers());
            assert!(gpu.prefer_canvas_snapshots());
            assert!(gpu.reuse_canvas_sources());
            assert!(!BrowserSurfacePolicy::for_navigator(ua, 5, false).reuse_canvas_sources());
            assert!(!BrowserSurfacePolicy::for_navigator(ua, 5, false).retain_startup_layers());
            assert!(!gpu.limit_speculation());
            assert!(gpu.allow_multisampling());
            assert!(gpu.ipad_safari_webgpu());
            assert!(gpu.reduce_attachment_memory());
            assert!(!BrowserSurfacePolicy::for_navigator(ua, 5, false).ipad_safari_webgpu());
            assert_eq!(gpu.idle_surface_scratch_budget(), Some(512 * 1024 * 1024));
            assert_eq!(gpu.capture_scratch_reuse_threshold(), Some(512 * 1024));
            assert_eq!(
                BrowserSurfacePolicy::for_navigator(ua, 5, false).capture_scratch_reuse_threshold(),
                None
            );
            assert_eq!(gpu.effective_max_surface_dimension(1, 8192), 2048);
            let web = WebSurfacePolicy::new(gpu);
            let tiling = gpu.scroller_tiling_policy();
            assert_eq!(
                web.prepared_tiling_policy(0, tiling).max_tile_backing_area,
                Some(2048. * 2048.)
            );
            let nested = web.prepared_tiling_policy(1, tiling);
            assert_eq!(nested.max_tile_backing_area, Some(MOBILE_TILE_PIXELS));
            assert_eq!(nested.max_tile_backing_width, Some(2048.));
            assert_eq!(nested.max_tile_backing_height, Some(2048.));
            assert!(BrowserSurfacePolicy::for_navigator(ua, 5, false).use_cpu_fallback());
        }
        assert!(!BrowserSurfacePolicy::for_navigator(DESKTOP, 0, true).ipad_safari_webgpu());
        assert!(!BrowserSurfacePolicy::for_navigator(DESKTOP, 0, true).reuse_canvas_sources());
        assert!(
            BrowserSurfacePolicy::for_navigator(IOS_SAFARI_USER_AGENT, 5, true)
                .reuse_canvas_sources()
        );
        assert!(
            !BrowserSurfacePolicy::for_navigator(IOS_SAFARI_USER_AGENT, 5, true)
                .ipad_safari_webgpu()
        );
        assert_eq!(
            BrowserSurfacePolicy::for_navigator(DESKTOP, 0, true).surface_dimension_cap,
            None
        );
    }
}
