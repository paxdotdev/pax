use crate::SiteTheme;
use pax_kit::pax_engine::pax_runtime::{
    BaseInstance, ExpandedNode, InstanceFlags, InstanceNode, InstantiationArgs,
};
use pax_kit::*;
use std::rc::Rc;

#[pax]
#[file("book_spread.pax")]
#[has_helpers]
pub struct BookSpread {
    pub turn: Property<f64>,
    #[pax(rust)]
    open: bool,
    pub animate: Property<bool>,
    pub light_mode: Property<bool>,
    pub pose: Property<BookPose>,
    pub page: Property<BookPageSize>,
    pub library_visible: Property<bool>,
    pub spines: Property<Vec<usize>>,
    pub window_frame: Property<f64>,
}

#[pax]
#[file("book_leaf.pax")]
pub struct BookLeaf {
    pub left: Property<bool>,
    pub opening: Property<bool>,
    pub show_print: Property<bool>,
    pub page: Property<BookPageSize>,
    pub light_mode: Property<bool>,
}

#[pax]
#[file("../examples/fixtures/circuit-board/src/circuit_logo.pax")]
pub struct BookFoil {
    pub fill: Property<Vec<Fill>>,
}

// Solid inputs skip subtree capture. Only the rear pass is occluded by the book.
#[pax]
#[primitive("pax_website::book_spread::LibraryLightInstance")]
pub struct LibraryLight {
    pub frame: Property<f64>,
    pub window_x: Property<f64>,
    pub window_y: Property<f64>,
    pub foreground: Property<bool>,
}

static LIBRARY_LIGHT: ShaderProgram = ShaderProgram {
    label: "LibraryLight",
    passes: &[ShaderPass {
        label: "Window light",
        source: concat!(
            "const warm_window = false; const light_divisor = 2.0;\n",
            include_str!("../../pax-film/src/book_light.wgsl"),
        ),
        parameters: &[
            ShaderParameter {
                name: "seconds",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "shelf",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "foreground",
                ty: ShaderParameterType::Float,
            },
            ShaderParameter {
                name: "window_origin",
                ty: ShaderParameterType::Vec2,
            },
        ],
        inputs: [ShaderInput::SolidColor([0; 4]); 2],
        downsample: 2,
    }],
};

pub struct LibraryLightInstance {
    base: BaseInstance,
}

impl InstanceNode for LibraryLightInstance {
    fn instantiate(args: InstantiationArgs) -> Rc<Self> {
        Rc::new(Self {
            base: BaseInstance::new(
                args,
                InstanceFlags {
                    invisible_to_slot: false,
                    invisible_to_raycasting: true,
                    layer: Layer::Canvas,
                    is_component: false,
                    is_slot: false,
                },
            ),
        })
    }

    fn base(&self) -> &BaseInstance {
        &self.base
    }

    fn resolve_debug(
        &self,
        f: &mut std::fmt::Formatter,
        _: Option<&ExpandedNode>,
    ) -> std::fmt::Result {
        f.debug_struct("LibraryLight").finish()
    }

    fn shader_effect(&self, node: &ExpandedNode) -> Option<ShaderEffect> {
        let parameters = node.with_properties_unwrapped(|light: &mut LibraryLight| {
            vec![
                ShaderValue::Float((light.frame.get() / 60.0) as f32),
                ShaderValue::Float(0.), // The website leaves the library in place.
                ShaderValue::Float(u8::from(light.foreground.get()) as f32),
                ShaderValue::Vec2([light.window_x.get() as f32, light.window_y.get() as f32]),
            ]
        });
        Some(ShaderEffect {
            program: &LIBRARY_LIGHT,
            parameters: vec![parameters],
            outset: 0.0,
            lighting: None,
        })
    }

    fn property_requires_occlusion_recompute(&self, _: &str) -> bool {
        false
    }
}

#[pax]
#[file("book_stamp.pax")]
pub struct BookStamp {
    pub light_mode: Property<bool>,
}

#[pax]
#[derive(PartialEq)]
pub struct BookPageSize {
    pub page_width: f64,
    pub page_height: f64,
    pub pane_width: f64,
    pub pane_height: f64,
    pub portrait: bool,
    pub stock_depth: f64,
    pub shelf_scale: f64,
    pub wash_top: f64,
    pub wash_height: f64,
    pub window_x: f64,
    pub window_y: f64,
}

#[pax]
#[derive(PartialEq)]
pub struct BookPose {
    pub offset_y: f64,
    pub lift_z: f64,
    pub offset_x: f64,
    pub scale: f64,
    pub roll: f64,
    pub pitch: f64,
    pub yaw: f64,
    pub fold: f64,
    pub hinge: f64,
    pub spine_width: f64,
    pub spine_z: f64,
    pub show_cube: bool,
    pub show_source: bool,
    pub frame: f64,
}

// Keep the binding on the book exactly as wide as its vacant slot on the shelf.
const SPINE_WIDTH: f64 = 83.;
const SPINE_HEIGHT: f64 = 800.;
const SPINE_PITCH: f64 = 84.;
const VOLUMES_PER_ROW: usize = 23;
const BOARD: f64 = 4.;
const HALF_GUTTER: f64 = 5.;

const OPEN_END: f64 = 104.;
const TURN_MS: f64 = 1500.;

struct SpreadSize {
    page_width: f64,
    page_height: f64,
    reading_height: f64,
    section_width: f64,
    spread_width: f64,
    viewport_height: f64,
    portrait: bool,
}

impl SpreadSize {
    fn new(width: f64, height: f64) -> Self {
        let compact = width < 900.;
        let portrait = compact && width < height;
        let section_width = width.max(1.);
        // Match the authoring copy and rule on both sides of the open book.
        // Only the stacked pages and the library extend to the viewport edges.
        let spread_width = if portrait {
            section_width
        } else if compact {
            (section_width - 48.).max(1.)
        } else {
            section_width * 0.88
        };
        let (page_width, page_height) = if portrait {
            ((height * 0.5 - HALF_GUTTER).max(1.), spread_width)
        } else {
            (
                (spread_width * 0.5 - HALF_GUTTER).max(1.),
                (height * 0.74).min(width * 0.52),
            )
        };
        let reading_height = if portrait {
            2. * (page_width + HALF_GUTTER)
        } else {
            page_height
        };
        Self {
            page_width,
            page_height,
            reading_height,
            section_width,
            spread_width,
            viewport_height: height,
            portrait,
        }
    }

    fn binding_depth(&self) -> f64 {
        (self.page_height * SPINE_WIDTH / (2. * SPINE_HEIGHT)).max(BOARD + 1.)
    }

    // The 23 volumes cover a 1920-unit row. Size the bindings by viewport
    // height, only enlarging them when the row would run out at either edge.
    fn library_scale(&self) -> f64 {
        (self.viewport_height / 1000.)
            .clamp(0.68, 1.08)
            .max(self.section_width / 1920.)
    }

    fn shelf_scale(&self) -> f64 {
        self.library_scale() * SPINE_HEIGHT / self.page_height.max(1.)
    }

    #[cfg(test)]
    fn max_projected_height(&self) -> f64 {
        (SPINE_HEIGHT * self.library_scale())
            .max(0.80 * self.viewport_height)
            .max(self.reading_height)
    }

    fn visible_columns(&self) -> Vec<usize> {
        let half_width = self.section_width / (2. * self.library_scale());
        (0..VOLUMES_PER_ROW)
            .filter(|&i| {
                let center = (i as f64 - (VOLUMES_PER_ROW / 2) as f64) * SPINE_PITCH;
                center.abs() < half_width + SPINE_PITCH / 2.
            })
            .collect()
    }

    fn shelf_center(&self) -> f64 {
        SPINE_HEIGHT * self.library_scale() / 2.
    }

    fn reading_top(&self, section_height: f64) -> f64 {
        section_height - BookSpread::reading_margin(self.viewport_height) - self.reading_height
    }

    // Start before the resting spread enters, but let the reader see the
    // shelf first on tall screens. Both edges are independent of the turn.
    fn should_open(&self, section_top: f64, section_bottom: f64) -> bool {
        section_top <= 0.75 * self.viewport_height
            && self.reading_top(section_bottom) <= 1.15 * self.viewport_height
    }

    fn pane_size(&self) -> (f64, f64) {
        let inset = (self.page_width - 24., self.page_height - 26.);
        if self.portrait {
            (inset.1, inset.0)
        } else {
            inset
        }
    }
}

#[helpers]
impl BookSpread {
    // Match the wash at the center of the shelf. Animate paint alpha directly
    // so the renderer need not capture the scene with and without the wash.
    pub fn spine_wash(frame: f64, light_mode: bool) -> Color {
        let fade = ((27. - frame) / 20.).clamp(0., 1.);
        let [r, g, b, a] = if light_mode {
            [252., 249., 242., 32. * fade]
        } else {
            [0., 0., 0., 80. * fade]
        };
        Color::from_rgba_0_1([r, g, b, a].map(|v| v / 255.))
    }

    pub fn reading_width(width: f64, height: f64) -> f64 {
        SpreadSize::new(width, height).pane_size().0
    }

    pub fn reading_height(width: f64, height: f64) -> f64 {
        SpreadSize::new(width, height).reading_height
    }

    pub fn backdrop_z(width: f64, height: f64) -> f64 {
        let size = SpreadSize::new(width, height);
        // Keep the shelves behind the furthest fore-edge, including the pitch of the boards.
        -(size.page_width
            + size.binding_depth()
            + size.page_height / 2. * 15_f64.to_radians().sin())
    }

    pub fn foreground_z(width: f64, height: f64) -> f64 {
        let size = SpreadSize::new(width, height);
        // The near shaft clears the cover at maximum lift. Copy sits above both.
        size.page_width * 1.5 + size.page_height
    }

    pub fn edge_rulings(vertical: bool) -> Vec<PathElement> {
        // All sixteen ink lines on an edge move together and share one stroke.
        // Leave a full interval at each end. A line touching the projected
        // silhouette can turn the code pane's rectangular cutout into a
        // raster mask just as the first strip of text comes into view.
        const LINES: usize = 16;
        let mut lines = Vec::with_capacity(LINES * 3);
        for i in 1..=LINES {
            let at = Size::Percent((i as f64 * 100. / (LINES + 1) as f64).into());
            let point = |percent: f64| {
                let along = Size::Percent(percent.into());
                if vertical {
                    PathElement::Point(at, along)
                } else {
                    PathElement::Point(along, at)
                }
            };
            lines.extend([point(0.), PathElement::Line, point(100.)]);
        }
        lines
    }
}

impl BookSpread {
    // The moving volume has cleared the beam by frame 36. Ease the air
    // to rest before the pages turn so the rear texture can be reused.
    fn window_frame(progress: f64) -> f64 {
        let frame = progress * OPEN_END;
        let settle = (frame - 36.).clamp(0., 10.);
        frame.min(36.) + settle * (1. - settle / 20.)
    }

    // A warm tile can already contain the resting shelf before any of it is
    // visible, especially in short windows. Give it the same light as the
    // first visible frame, then stop when the section has passed above us.
    fn prepare_library_light(top: f64, height: f64, viewport: f64) -> bool {
        viewport > 0. && top < 2. * viewport && top + height > 0.
    }

    pub(crate) fn section_inset(height: f64) -> f64 {
        (height * 0.1).clamp(60., 108.).round()
    }

    pub(crate) fn reading_margin(height: f64) -> f64 {
        Self::section_inset(height) / 2.
    }

    pub fn proximity(&mut self, ctx: &NodeContext, event: Event<ViewportProximityChange>) {
        let bounds = event.current.bounds;
        let height = ctx.viewport.get().height;
        self.library_visible.set_if_neq(Self::prepare_library_light(
            bounds.y0,
            bounds.height(),
            height,
        ));
        let open = SpreadSize::new(bounds.width(), height).should_open(bounds.y0, bounds.y1);
        let turn = self.turn.local();
        let target = if open { 1. } else { 0. };
        if !self.animate.get() || !event.current.is_in_viewport() {
            // A jump past the whole section shouldn't leave a turn running offscreen.
            turn.cancel_transitions();
            turn.set_if_neq(target);
        } else if open != self.open {
            // The pose already eases the lift and the hinges independently.
            // Run its clock at the same speed through a partial reversal.
            let duration = TURN_MS * (target - turn.get()).abs();
            turn.cancel_transitions();
            turn.ease_to(
                target,
                Duration::Milliseconds(duration.max(1.).into()),
                EasingCurve::Linear,
            );
        }
        self.open = open;
    }

    pub fn mount(&mut self, ctx: &NodeContext) {
        let turn = self.turn.local();
        let animate = self.animate.local();
        let deps = [animate.untyped(), turn.untyped()];
        let playhead = LocalProperty::computed_with_cutoff(
            move || if animate.get() { turn.get() } else { 1. },
            &deps,
            PartialEq::eq,
        );
        let light = playhead.clone();
        self.window_frame
            .replace_with(LocalProperty::computed_with_cutoff(
                move || Self::window_frame(light.get()),
                &[playhead.untyped()],
                PartialEq::eq,
            ));

        let bounds = ctx.bounds_self.clone();
        let viewport = ctx.viewport.clone();
        let column_bounds = bounds.clone();
        let column_viewport = viewport.clone();
        self.spines
            .replace_with(LocalProperty::computed_with_cutoff(
                move || {
                    SpreadSize::new(column_bounds.get().0, column_viewport.get().height)
                        .visible_columns()
                },
                &[bounds.untyped(), viewport.untyped()],
                PartialEq::eq,
            ));
        let page_bounds = bounds.clone();
        let page_viewport = viewport.clone();
        self.page.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                let (width, height) = page_bounds.get();
                let size = SpreadSize::new(width, page_viewport.get().height);
                let scale = size.library_scale();
                let copy_bottom =
                    size.reading_top(height) - Self::section_inset(size.viewport_height);
                let margin = Self::reading_margin(size.viewport_height);
                let (pane_width, pane_height) = size.pane_size();
                BookPageSize {
                    page_width: size.page_width,
                    page_height: size.page_height,
                    pane_width,
                    pane_height,
                    portrait: size.portrait,
                    stock_depth: size.binding_depth() - BOARD,
                    shelf_scale: scale,
                    // The copy starts two margins down. Fade from one margin
                    // above its first line to 1.6 margins below its last.
                    wash_top: margin,
                    wash_height: (copy_bottom + 0.6 * margin).max(0.),
                    window_x: (1920. - width / scale) * 0.5,
                    window_y: (copy_bottom / scale - 130.).clamp(90., 550.),
                }
            },
            &[bounds.untyped(), viewport.untyped()],
            PartialEq::eq,
        ));
        let deps = [bounds.untyped(), viewport.untyped(), playhead.untyped()];
        self.pose.replace_with(LocalProperty::computed_with_cutoff(
            move || {
                let (width, height) = bounds.get();
                let size = SpreadSize::new(width, viewport.get().height);
                let reading_y = size.reading_top(height) + size.reading_height / 2.;
                BookPose::sample(playhead.get(), &size, size.shelf_center(), reading_y)
            },
            &deps,
            PartialEq::eq,
        ));
    }
}

impl BookPose {
    fn sample(progress: f64, size: &SpreadSize, shelf_y: f64, reading_y: f64) -> Self {
        let ease = |value: f64| {
            let t = value.clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        // The live spread must be at its final document position on the
        // first flat frame. Only the film needs a hold after the turn.
        let frame = progress * OPEN_END;
        let draw = ease((frame - 7.) / 39.);
        // Begin opening at the end of the lift. The extra travel for the
        // turn reduces angular steps near the edge-on pose in both directions.
        let open_start = 46.;
        let open = ease((frame - open_start) / (OPEN_END - open_start));
        let yaw = (180. - 55. * ease((frame - 9.) / 36.)) * (1. - open);
        let fold = 90. * (1. - open);
        let wrist = ease((frame - 6.) / 15.) * (1. - ease((frame - 21.) / (open_start - 21.)));
        let roll = if size.portrait {
            90. * ease((frame - 10.) / (open_start - 10.)) - 4. * wrist
        } else {
            -4. * wrist
        };
        let pitch = -10. * wrist;
        let lift = size.page_width * 0.30 * draw * (1. - open);
        let shelf_scale = size.shelf_scale();
        let camera_scale = shelf_scale + (1. - shelf_scale) * draw + 0.09 * draw * (1. - open);
        let (s, c) = fold.to_radians().sin_cos();
        let hinge = HALF_GUTTER * c;
        // Join the back face of the spine to the outside hinge corners of both covers.
        let binding_depth = size.binding_depth();
        let stock = binding_depth - BOARD;
        let spine_width = 2. * (hinge + binding_depth * s);
        let spine_z = -binding_depth * c + BOARD / 2.;
        let (sy, cy) = yaw.to_radians().sin_cos();
        let (sp, cp) = pitch.to_radians().sin_cos();
        let (sr, cr) = roll.to_radians().sin_cos();
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        // Center the projected silhouette of the boards, paper blocks and binding.
        let mut edge = |x: f64, z: f64, height: f64| {
            let mid_x = cr * x + sr * sp * z;
            let mid_y = sr * x - cr * sp * z;
            let half_x = (sr * cp * height / 2.).abs();
            let half_y = (cr * cp * height / 2.).abs();
            min_x = min_x.min(mid_x - half_x);
            max_x = max_x.max(mid_x + half_x);
            min_y = min_y.min(mid_y - half_y);
            max_y = max_y.max(mid_y + half_y);
        };
        for x in [-spine_width / 2., spine_width / 2.] {
            for z in [spine_z - BOARD / 2., spine_z + BOARD / 2.] {
                edge(x * cy + z * sy, -x * sy + z * cy, size.page_height);
            }
        }
        for side in [-1., 1.] {
            let (sin, cos) = (yaw - side * fold).to_radians().sin_cos();
            for (length, height, front, back) in [
                (size.page_width, size.page_height, -stock, -(stock + BOARD)),
                (size.page_width - 4., size.page_height - 8., 0., -stock),
            ] {
                for x in [0., side * length] {
                    for z in [front, back] {
                        edge(
                            side * hinge * cy + x * cos + z * sin,
                            -side * hinge * sy - x * sin + z * cos,
                            height,
                        );
                    }
                }
            }
        }
        // Interpolate in document space to land at the reserved reading position.
        let center = shelf_y + (reading_y - shelf_y) * ease(progress);
        let shelf_top = shelf_y - size.page_height * shelf_scale / 2.;
        let reading_top = reading_y - size.reading_height / 2.;
        let copy_bottom = reading_top - BookSpread::section_inset(size.viewport_height);
        let clear = ease((frame - 7.) / (open_start - 7.));
        let top_limit = shelf_top + (copy_bottom + 0.04 * size.viewport_height - shelf_top) * clear;
        // Keep the fore-edge in view once the cover has left the shelf.
        // A very wide or short viewport can start with a taller binding.
        let half_height = (0.40 * size.viewport_height).max(0.5 * size.reading_height);
        let overhang = (shelf_y - shelf_top - half_height).max(0.) * (1. - draw);
        let bottom_limit = center + half_height + overhang;
        let height = ((0.72 + 0.14 * open) * size.viewport_height)
            .max(size.reading_height)
            .max(SPINE_HEIGHT * size.library_scale() * (1. - draw))
            .min(2. * (half_height + overhang))
            .min((bottom_limit - top_limit).max(1.));
        let scale = (size.spread_width / (max_x - min_x))
            .min(height / (max_y - min_y))
            .min(camera_scale);
        let top = (center - 0.5 * scale * (max_y - min_y)).max(top_limit);
        Self {
            frame,
            offset_y: top - scale * min_y,
            lift_z: lift,
            offset_x: -scale * (min_x + max_x) * 0.5,
            scale,
            roll,
            pitch,
            yaw,
            fold,
            hinge,
            spine_width,
            spine_z,
            // The near leaf completely covers the inset source until the
            // binding turns past edge-on, even when the page faces the camera.
            show_cube: fold < 90. && yaw + fold < 90.,
            show_source: yaw < 90.,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_kit::math::{Generic, Point3, Transform3, Vector3};

    #[test]
    fn spine_wash_matches_the_shelf_and_fades_without_rounding_alpha() {
        for (frame, level) in [(0., 80.), (7., 80.), (17.125, 39.5), (27., 0.), (45., 0.)] {
            let [r, g, b, a] = BookSpread::spine_wash(frame, false).to_rgba_0_1();
            assert_eq!([r, g, b], [0.; 3]);
            assert!((255. * a - level).abs() < 1e-10);
            let [r, g, b, a] = BookSpread::spine_wash(frame, true).to_rgba_0_1();
            assert_eq!([r, g, b].map(|v| (v * 255.).round()), [252., 249., 242.]);
            assert!((255. * a - level * 0.4).abs() < 1e-10);
        }
    }

    #[test]
    fn first_exposed_code_has_a_pixel_of_clearance_from_the_edge_rulings() {
        let stock = SpreadSize::new(440., 796.).binding_depth() - BOARD;
        let lines = BookSpread::edge_rulings(true);
        // At the first sliver of print, measure the edge of each stroke
        // in the opposite page's coordinates. Its WebKit cutout needs an
        // antialiasing margin of one backing pixel around the outline.
        for yaw in 85..=89 {
            let yaw = (yaw as f64).to_radians();
            let fold = yaw * 90. / 125.;
            let projection = (yaw + fold).sin() / (yaw - fold).cos();
            for line in lines.chunks_exact(3) {
                let PathElement::Point(Size::Percent(at), _) = &line[0] else {
                    panic!("expected a vertical paper ruling");
                };
                let position = at.to_float() / 100.;
                let inset = position.min(1. - position) * stock - 0.65 / 2.;
                assert!(inset * projection * 3. >= 1.);
            }
        }
    }

    #[test]
    fn the_resting_light_covers_the_fold_and_the_first_warm_viewport() {
        let lit = |top, viewport| BookSpread::prepare_library_light(top, 1600., viewport);
        assert!(lit(796., 796.));
        assert!(lit(737., 480.));
        assert!(lit(479., 480.));
        assert!(lit(-1599., 480.));
        assert!(!lit(-1600., 480.));
        assert!(!lit(960., 480.));
        assert!(!lit(0., 0.));
    }

    #[test]
    fn dust_stops_after_the_lift_and_retraces_on_return() {
        for frame in [0., 7., 8., 21., 28., 36.] {
            assert!((BookSpread::window_frame(frame / OPEN_END) - frame).abs() < 1e-8);
        }
        let at = |step: usize| BookSpread::window_frame(step as f64 / 1040.);
        let mut last = at(0);
        for step in 1..=1040 {
            let frame = at(step);
            assert!((0.0..=0.1000001).contains(&(frame - last)));
            if step >= 460 {
                assert_eq!(frame, 41.);
            }
            last = frame;
        }
        assert_eq!(LIBRARY_LIGHT.passes[0].downsample, 2);
    }

    #[test]
    fn the_library_crops_about_xii_and_stays_mounted_on_reversal() {
        let mut last_count = 0;
        for width in [320., 390., 844., 1280., 1800., 2560.] {
            let size = SpreadSize::new(width, 844.);
            let scale = size.library_scale();
            let columns = size.visible_columns();
            assert!(scale * 1920. >= width);
            assert!((columns[0] as f64 * 84. - 966.) * scale <= -width / 2.);
            assert_eq!(columns[columns.len() / 2], 11);
            assert!(columns.len() >= last_count);
            last_count = columns.len();
            if width < 900. {
                assert_eq!(scale, 0.844);
                assert!(columns.len() < 15);
            }
        }
        let template = include_str!("book_spread.pax");
        let (book, shelf) = template.rsplit_once("if self.animate {").unwrap();
        let (clip, light) = book.split_once("if self.library_visible").unwrap();
        assert!(clip.contains("BookSpread::foreground_z"));
        // A wash outside the book surface masks its light with one flat opacity.
        let (_, foreground) = clip.split_once("<Scroller ").unwrap();
        assert!(foreground.contains("class=\"reading_wash\""));
        assert!(!foreground.contains("</Scroller>"));
        assert!(light.contains("foreground=true"));
        assert!(book.contains("book-xii.png") && !book.contains("if self.pose.yaw"));
        assert!(book.contains("slot(0)") && book.contains("slot(1)"));
        assert!(shelf.contains("in self.spines"));
        assert!(shelf.contains("if column != 11"));
        assert_eq!(shelf.matches("book-numerals.png").count(), 1);
        assert!(shelf.contains("<Rectangle class=\"lower_binding\""));
        assert_eq!(shelf.matches("<Image class=\"binding\"").count(), 1);
        assert!(!template.contains("<Text"));
        assert_eq!(template.matches("if self.library_visible").count(), 2);
    }

    #[test]
    fn the_same_volumes_line_up_with_the_bindings_at_every_crop() {
        let full = SpreadSize::new(1920., 1000.).visible_columns();
        assert_eq!(full.len(), 23);
        for &column in &full {
            let center = 960. + (column as f64 - 11.) * SPINE_PITCH;
            assert_eq!(center, -6. + 84. * column as f64 + 42.);
        }
        let phone = SpreadSize::new(390., 844.).visible_columns();
        let start = (full.len() - phone.len()) / 2;
        assert!(phone == full[start..start + phone.len()]);
    }

    #[test]
    fn the_same_resting_edge_triggers_both_directions_and_stays_open_above() {
        for (width, height) in [(1440., 900.), (844., 390.), (390., 844.), (820., 1180.)] {
            let size = SpreadSize::new(width, height);
            let bottom = 1.15 * height + size.reading_height + BookSpread::reading_margin(height);
            for delta in [1., -1., -height, -3. * height, -1., 1.] {
                assert_eq!(
                    size.should_open(0.6 * height + delta, bottom + delta),
                    delta < 0.
                );
                assert_eq!(
                    size.should_open(0.75 * height + delta, bottom - 10. + delta),
                    delta < 0.
                );
            }
        }
    }

    #[test]
    fn the_projected_binding_and_leaves_stay_centered_and_fit_during_the_turn() {
        for (width, height, side_inset) in [
            (1440., 900., 86.4),
            (2560., 1080., 153.6),
            (900., 1080., 54.),
            (899., 1080., 0.),
            (844., 390., 24.),
            (440., 796., 0.),
            (390., 844., 0.),
            (360., 640., 0.),
            (320., 480., 0.),
        ] {
            let size = SpreadSize::new(width, height);
            let rear_z = BookSpread::backdrop_z(width, height);
            let front_z = BookSpread::foreground_z(width, height);
            let copy_bottom = if size.portrait { 488. } else { 378. };
            let reading_top = copy_bottom + BookSpread::section_inset(height);
            let reading_y = reading_top + size.reading_height / 2.;
            let section = reading_top + size.reading_height + BookSpread::reading_margin(height);
            assert!((size.reading_top(section) - reading_top).abs() < 1e-8);
            let stock = size.binding_depth() - BOARD;
            let shelf_y = size.shelf_center();
            for step in 0..=100 {
                let pose = BookPose::sample(step as f64 / 100., &size, shelf_y, reading_y);
                let root = Transform3::<Generic>::translate(Vector3::new(
                    pose.offset_x,
                    pose.offset_y,
                    pose.lift_z,
                )) * Transform3::<Generic>::scale(Vector3::new(
                    pose.scale, pose.scale, 1.,
                )) * Transform3::<Generic>::rotate_z(pose.roll.to_radians())
                    * Transform3::<Generic>::rotate_x(pose.pitch.to_radians())
                    * Transform3::<Generic>::rotate_y(pose.yaw.to_radians());
                let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
                let (mut top, mut bottom) = (f64::INFINITY, f64::NEG_INFINITY);
                let mut measure =
                    |transform: Transform3<Generic>, xs: [f64; 2], height: f64, zs: [f64; 2]| {
                        for x in xs {
                            for y in [-height / 2., height / 2.] {
                                for z in zs {
                                    let p = transform.project_point(Point3::new(x, y, z)).unwrap();
                                    assert!(p.y >= -1e-8, "{width}×{height}, step {step}");
                                    assert!(
                                        p.z > rear_z && p.z < front_z,
                                        "{width}×{height}, step {step}"
                                    );
                                    left = left.min(p.x);
                                    right = right.max(p.x);
                                    top = top.min(p.y);
                                    bottom = bottom.max(p.y);
                                }
                            }
                        }
                    };
                measure(
                    root,
                    [-pose.spine_width / 2., pose.spine_width / 2.],
                    size.page_height,
                    [pose.spine_z - BOARD / 2., pose.spine_z + BOARD / 2.],
                );
                for side in [-1., 1.] {
                    let hinge = root
                        * Transform3::<Generic>::translate(Vector3::new(side * pose.hinge, 0., 0.))
                        * Transform3::<Generic>::rotate_y(-side * pose.fold.to_radians());
                    let origin = hinge.project_point(Point3::new(0., 0., 0.)).unwrap();
                    let normal_tip = hinge.project_point(Point3::new(0., 0., 1.)).unwrap();
                    let print_visible = if side < 0. {
                        pose.show_cube
                    } else {
                        pose.show_source
                    };
                    let exposed = side < 0. || pose.yaw < 90.;
                    assert_eq!(
                        print_visible,
                        exposed && pose.fold < 90. && normal_tip.z > origin.z
                    );
                    let cover_corner = hinge
                        .project_point(Point3::new(0., 0., -(stock + BOARD)))
                        .unwrap();
                    let spine_corner = root
                        .project_point(Point3::new(
                            side * pose.spine_width / 2.,
                            0.,
                            pose.spine_z - BOARD / 2.,
                        ))
                        .unwrap();
                    assert!((cover_corner.x - spine_corner.x).abs() < 1e-8);
                    assert!((cover_corner.y - spine_corner.y).abs() < 1e-8);
                    assert!((cover_corner.z - spine_corner.z).abs() < 1e-8);
                    measure(
                        hinge,
                        [0., side * size.page_width],
                        size.page_height,
                        [-(stock + BOARD), -stock],
                    );
                    measure(
                        hinge,
                        [0., side * (size.page_width - 4.)],
                        size.page_height - 8.,
                        [-stock, 0.],
                    );
                }
                assert!((left + right).abs() < 1e-8, "{width}×{height}, step {step}");
                assert!(right - left <= width - 2. * side_inset + 1e-8);
                assert!(bottom - top <= size.max_projected_height() + 1e-8);
                if pose.fold < 90. {
                    assert!(top > copy_bottom, "{width}×{height}, step {step}");
                }
                assert!(bottom <= section + 1e-8, "{width}×{height}, step {step}");
                if step == 0 {
                    assert!(
                        top.abs() < 1e-8,
                        "the closed binding starts at the section edge"
                    );
                    let content_width = SPINE_WIDTH * size.library_scale();
                    assert!((right - left - content_width).abs() < 1e-8);
                    assert_eq!(pose.lift_z, 0.);
                    assert!(((top + bottom) / 2. - shelf_y).abs() < 1e-8);
                    assert_eq!((pose.roll, pose.yaw), (0., 180.));
                } else if step == 100 {
                    assert!((left + width / 2. - side_inset).abs() < 1e-8);
                    assert!((width / 2. - right - side_inset).abs() < 1e-8);
                    assert_eq!(pose.roll, if side_inset == 0. { 90. } else { 0. });
                    assert!(((top + bottom) / 2. - reading_y).abs() < 1e-8);
                    assert_eq!(pose.fold, 0.);
                    assert_eq!(pose.lift_z, 0.);
                } else if pose.frame > 7. {
                    assert!(pose.fold > 0.);
                    assert!(pose.lift_z > 0.);
                }
                if size.portrait && (pose.show_cube || pose.show_source) {
                    assert_eq!(pose.roll, 90.);
                    assert_eq!(pose.pitch, 0.);
                }
            }
        }
    }
}
