use led_oscilloscope::display::{Cell, Display};
use pax_kit::*;
use paxflix::{catalog, shelves, Movie, Shelf};
// Pax templates refer to these components by name.
#[allow(unused_imports)]
use {
    crate::InkDot,
    calculator::Calculator,
    led_oscilloscope::InstrumentKnob,
    paxflix::{CinemaTheme, FilmArtwork},
};

#[pax]
#[file("devices.pax")]
pub struct Devices {
    pub frame: Property<f64>,
    pub focus: Property<f64>,
    pub tablet: Property<DevicePose>,
    pub monitor: Property<DevicePose>,
    pub laptop: Property<DevicePose>,
    pub phone: Property<DevicePose>,
    pub redo: Property<DevicePose>,
}

#[pax]
#[file("device_screen.pax")]
pub struct DeviceScreen {
    pub name: Property<String>,
    pub frame: Property<f64>,
}

#[pax]
#[file("device_sources.pax")]
pub struct DeviceSources {
    pub frame: Property<f64>,
    pub arc: Property<Vec<PathElement>>,
    pub plot: Property<Vec<PathElement>>,
    pub angle: Property<f64>,
    pub depth: Property<f64>,
    pub darkness: Property<f64>,
}

#[pax]
#[file("devices_cinema.pax")]
pub struct FilmTablet {
    pub frame: Property<f64>,
    pub down: Property<f64>,
    pub across: Property<f64>,
    pub detail: Property<f64>,
    pub tap: Property<f64>,
    pub swipe_up: Property<f64>,
    pub swipe_left: Property<f64>,
    pub exchange: Property<f64>,
    pub rows: Property<Vec<Shelf>>,
    pub movie: Property<Movie>,
}

impl FilmTablet {
    pub fn mount(&mut self, _: &NodeContext) {
        let mut rows = shelves(&catalog());
        rows.truncate(6);
        let target = rows[3]
            .movies
            .iter()
            .position(|m| m.slug == "wildflower-summer")
            .expect("Wildflower Summer in Escape the everyday");
        self.movie.set(rows[3].movies[target].clone());
        self.rows.set(rows);

        // Fourth shelf at y=128, then center the selected card on the tablet.
        let y = 420. + 3. * 345. - 60.;
        let x = 40. + 308. * target as f64 + 146. - 512.;
        for (offset, start, distance, trace) in [
            (&self.down, 226., y, VERTICAL),
            (&self.across, 311., x, HORIZONTAL),
        ] {
            let frame = self.frame.local();
            offset.replace_with(LocalProperty::computed(
                move || {
                    let sample = ((frame.get() - start).max(0.) as usize).min(trace.len() - 1);
                    distance * trace[sample] as f64 / *trace.last().unwrap() as f64
                },
                &[self.frame.untyped()],
            ));
        }
    }
}

// Chrome touch scrollTop / scrollLeft recorded via CDP dispatchTouchEvent
// on native 1024×700 and 1024×255 scrollports. The drag ends at frames 22
// and 18. Sample observed positions through rest, retimed to 78 and 66
// film frames. Distance alone scales to the selected shelf and card.
const VERTICAL: &[u16] = &[
    0, 18, 37, 55, 73, 93, 115, 136, 160, 184, 209, 234, 259, 286, 314, 342, 370, 399, 429, 459,
    490, 522, 555, 573, 589, 611, 640, 670, 696, 721, 746, 770, 791, 812, 832, 850, 867, 885, 900,
    915, 929, 942, 956, 967, 978, 989, 999, 1008, 1016, 1025, 1032, 1039, 1046, 1052, 1058, 1063,
    1069, 1073, 1077, 1081, 1085, 1089, 1092, 1096, 1098, 1101, 1103, 1104, 1106, 1107, 1109, 1110,
    1111, 1112, 1113, 1114, 1114, 1115, 1115,
];
const HORIZONTAL: &[u16] = &[
    0, 30, 60, 91, 121, 155, 189, 227, 265, 306, 348, 392, 435, 481, 527, 575, 623, 674, 726, 753,
    778, 817, 861, 903, 942, 980, 1014, 1046, 1076, 1104, 1131, 1156, 1179, 1201, 1221, 1240, 1258,
    1274, 1289, 1303, 1316, 1329, 1340, 1350, 1360, 1369, 1377, 1385, 1392, 1398, 1404, 1409, 1414,
    1419, 1423, 1427, 1430, 1432, 1435, 1437, 1439, 1441, 1442, 1444, 1445, 1446, 1446,
];

#[pax]
pub struct DevicePose {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub roll: f64,
}

#[derive(Clone, Copy)]
enum Device {
    Monitor,
    Laptop,
    Calculator,
    Redo,
    Tablet,
}

impl Device {
    fn pose(self, frame: f64) -> DevicePose {
        // Project two arcs of the carousel. The backs travel right while
        // the foreground swings left. Keep their screens legible face-on.
        let sweep = (frame - 85.) / 165. - 0.47 * (-frame / 24.).exp();
        let t = ((frame - 118.) / 104.).clamp(0., 1.);
        let track = t * t * (3. - 2. * t);
        match self {
            Self::Monitor | Self::Laptop => {
                let monitor = matches!(self, Self::Monitor);
                let theta = 0.82 * sweep + if monitor { -0.54 } else { 0.54 };
                let (side, depth) = theta.sin_cos();
                DevicePose {
                    x: 960. + 890. * side - 315. * track,
                    y: 642. - 203. * depth + 40. * track,
                    zoom: (if monitor { 95. } else { 67. }) * (1.1 - 0.12 * depth - 0.15 * track),
                    roll: -4. * side,
                }
            }
            Self::Calculator | Self::Redo => {
                let right = matches!(self, Self::Redo);
                let theta = (if right { 0.92 } else { -0.92 }) - 0.74 * sweep;
                let (side, depth) = theta.sin_cos();
                DevicePose {
                    x: 960. + 828. * side + if right { 318. * track } else { -318. * track },
                    y: 623. + 134. * depth + 120. * track,
                    zoom: 51. + 15. * depth + 12. * track,
                    roll: 6. * side,
                }
            }
            Self::Tablet => {
                // Follow the tablet out of its turn, with a slow push through
                // the browse and detail beats. Keep the headings in clear air.
                let (side, depth) = (-0.94 * sweep).sin_cos();
                let wide = 1. - track;
                DevicePose {
                    x: 960. + 852. * side * wide,
                    y: 620. + 147. * depth * wide - 120. * track * wide,
                    zoom: (49. + 16. * depth) * wide + (101. + 5. * frame / 480.) * track,
                    roll: 7. * side * wide,
                }
            }
        }
    }
}

fn px(v: f64) -> Size {
    Size::Pixels(v.into())
}

fn point(x: f64, y: f64) -> PathElement {
    PathElement::Point(px(x), px(y))
}

impl Devices {
    pub fn mount(&mut self, _: &NodeContext) {
        for (target, device) in [
            (&self.monitor, Device::Monitor),
            (&self.laptop, Device::Laptop),
            (&self.phone, Device::Calculator),
            (&self.redo, Device::Redo),
            (&self.tablet, Device::Tablet),
        ] {
            let frame = self.frame.local();
            target.replace_with(LocalProperty::computed(
                move || device.pose(frame.get()),
                &[self.frame.untyped()],
            ));
        }
    }
}

impl DeviceSources {
    // The calculator writes its complete plot when it mounts or resizes.
    // Retain that original plot and reveal whole segments on every seek,
    // including the first frame after returning from the tablet closeup.
    pub fn on_pre_render(&mut self, _: &NodeContext) {
        let frame = self.frame.get();
        if frame >= 222. {
            return;
        }
        let current = self.arc.read(Vec::len);
        if current > self.plot.read(Vec::len) {
            self.plot.set(self.arc.get());
        }
        let t = ((frame - 12.) / 95.).clamp(0., 1.);
        // Each segment is a point, a line command and its endpoint.
        let segments = self.plot.read(Vec::len) / 3;
        let count = (t * segments as f64) as usize * 3;
        if current != count {
            self.arc.set(self.plot.read(|path| path[..count].to_vec()));
        }
    }

    pub fn mount(&mut self, _: &NodeContext) {
        // The 560 ms cosine flip and upright face swap from Redo's card_motion.
        let frame = self.frame.local();
        let rotation = LocalProperty::computed(
            move || {
                let t = ((frame.get() - 84.) / (0.56 * 60.)).clamp(0., 1.);
                90. * (1. - (std::f64::consts::PI * t).cos())
            },
            &[self.frame.untyped()],
        );
        let angle = rotation.clone();
        self.angle.replace_with(LocalProperty::computed(
            move || {
                if angle.get() < 90. {
                    angle.get()
                } else {
                    angle.get() - 180.
                }
            },
            &[rotation.untyped()],
        ));
        // Keep the trailing edge just clear of the phone's screen.
        let edge = rotation.clone();
        self.depth.replace_with(LocalProperty::computed(
            move || 2. + 170. * edge.get().to_radians().sin().abs(),
            &[rotation.untyped()],
        ));
        let mix = rotation.clone();
        self.darkness.replace_with(LocalProperty::computed(
            move || 0.5 - mix.get().to_radians().cos() * 0.5,
            &[rotation.untyped()],
        ));
    }
}

#[pax]
#[file("devices_scope.pax")]
pub struct FilmScope {
    pub frame: Property<f64>,
    pub grid: Property<Vec<PathElement>>,
    pub cyan: Property<Vec<PathElement>>,
    pub magenta: Property<Vec<PathElement>>,
    pub yellow: Property<Vec<PathElement>>,
}

impl FilmScope {
    pub fn mount(&mut self, _: &NodeContext) {
        let mut matrix = Display::default();
        matrix.resize(47);
        self.grid.set(lamps(&matrix, Cell::Off));
        for (target, channel) in [
            (&self.cyan, Cell::Cyan),
            (&self.magenta, Cell::Magenta),
            (&self.yellow, Cell::Yellow),
        ] {
            let frame = self.frame.local();
            target.replace_with(LocalProperty::computed(
                move || {
                    let mut display = Display::default();
                    display.resize(47);
                    display.compose(frame.get() / 27., 0, [0.92, 0.69, 0.44], [0.5; 3]);
                    lamps(&display, channel)
                },
                &[self.frame.untyped()],
            ));
        }
    }
}

fn lamps(display: &Display, channel: Cell) -> Vec<PathElement> {
    let mut path = Vec::new();
    for (i, cell) in display.cells.iter().enumerate() {
        if *cell != channel {
            continue;
        }
        let x = (i % display.columns) as f64 * 12. + 6.;
        let y = (i / display.columns) as f64 * 12. + 6.;
        let r = if channel == Cell::Off { 4.4 } else { 5.1 };
        let k = r * 0.5522847498;
        path.extend([
            point(x + r, y),
            PathElement::Cubic(px(x + r), px(y + k), px(x + k), px(y + r)),
            point(x, y + r),
            PathElement::Cubic(px(x - k), px(y + r), px(x - r), px(y + k)),
            point(x - r, y),
            PathElement::Cubic(px(x - r), px(y - k), px(x - k), px(y - r)),
            point(x, y - r),
            PathElement::Cubic(px(x + k), px(y - r), px(x + r), px(y - k)),
            point(x + r, y),
            PathElement::Close,
        ]);
    }
    path
}
