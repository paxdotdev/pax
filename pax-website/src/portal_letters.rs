//! Centerlines for the Portal sign. The two runs share a baseline in the
//! 1200 × 200 layout and can be stacked without changing the letterforms.
use pax_kit::{PathElement, Size};

struct Tubing {
    left: i32,
    path: Vec<PathElement>,
}

impl Tubing {
    fn new(left: i32) -> Self {
        Self {
            left,
            path: Vec::new(),
        }
    }

    fn point(&self, x: i32, y: i32) -> (Size, Size) {
        (
            Size::Pixels(((x - self.left) as f64).into()),
            Size::Pixels(((y - 36) as f64).into()),
        )
    }

    fn end(&mut self, x: i32, y: i32) -> &mut Self {
        let (x, y) = self.point(x, y);
        self.path.push(PathElement::Point(x, y));
        self
    }

    fn start(&mut self, x: i32, y: i32) -> &mut Self {
        if !self.path.is_empty() {
            self.path.push(PathElement::Empty);
        }
        self.end(x, y)
    }

    fn line(&mut self, x: i32, y: i32) -> &mut Self {
        self.path.push(PathElement::Line);
        self.end(x, y)
    }

    fn curve(&mut self, a: i32, b: i32, c: i32, d: i32, x: i32, y: i32) -> &mut Self {
        let (a, b) = self.point(a, b);
        let (c, d) = self.point(c, d);
        self.path.push(PathElement::Cubic(a, b, c, d));
        self.end(x, y)
    }

    fn round_o(&mut self, x: i32) {
        self.start(x, 106)
            .curve(x + 15, 106, x + 20, 121, x + 20, 138)
            .curve(x + 20, 156, x + 13, 170, x, 170)
            .curve(x - 15, 170, x - 20, 157, x - 20, 138)
            .curve(x - 20, 119, x - 14, 106, x, 106);
    }

    fn short_n(&mut self, x: i32) {
        self.start(x, 107).line(x, 169);
        self.start(x, 130)
            .curve(x, 100, x + 34, 96, x + 34, 124)
            .line(x + 34, 169);
    }
}

pub(super) fn coming_soon() -> Vec<PathElement> {
    let mut t = Tubing::new(34);
    t.start(94, 96)
        .curve(88, 65, 42, 62, 42, 122)
        .curve(42, 184, 88, 179, 94, 150);
    t.round_o(125);
    t.start(159, 107).line(159, 169);
    for x in [159, 190] {
        t.start(x, 125)
            .curve(x, 100, x + 31, 99, x + 31, 123)
            .line(x + 31, 169);
    }
    t.start(237, 86)
        .line(237, 87)
        .start(237, 107)
        .line(237, 169);
    t.short_n(259);
    t.start(346, 107)
        .line(346, 171)
        .curve(346, 201, 315, 201, 310, 183);
    t.start(346, 135)
        .curve(346, 96, 308, 96, 308, 135)
        .curve(308, 177, 346, 174, 346, 140);
    t.start(414, 116)
        .curve(409, 100, 384, 103, 384, 120)
        .curve(384, 138, 417, 132, 417, 153)
        .curve(417, 174, 389, 176, 383, 158);
    t.round_o(448);
    t.round_o(500);
    t.short_n(535);
    t.start(594, 116)
        .line(594, 117)
        .start(594, 156)
        .line(594, 157);
    t.path
}

pub(super) fn portal() -> Vec<PathElement> {
    let mut t = Tubing::new(596);
    // A low swash on the first P echoes the return stroke of the final l.
    t.start(696, 66)
        .curve(657, 133, 642, 204, 617, 205)
        .curve(605, 206, 602, 194, 609, 185);
    t.start(634, 104)
        .curve(611, 79, 672, 34, 716, 50)
        .curve(768, 69, 718, 153, 655, 128);
    t.start(767, 123)
        .curve(750, 92, 699, 156, 719, 164)
        .curve(733, 170, 754, 141, 767, 120)
        .curve(755, 139, 746, 162, 759, 162)
        .curve(768, 162, 785, 142, 800, 126);
    t.start(797, 112).curve(811, 142, 814, 185, 852, 143);
    t.start(836, 110).line(783, 164);
    t.start(941, 64).curve(919, 101, 899, 142, 878, 183);
    t.start(877, 104)
        .curve(853, 81, 916, 30, 961, 47)
        .curve(1015, 68, 955, 151, 898, 126);
    t.start(993, 114)
        .curve(978, 115, 948, 153, 969, 163)
        .curve(991, 173, 1025, 113, 996, 114)
        .curve(974, 118, 1008, 151, 1038, 105)
        .curve(1044, 92, 1024, 101, 1033, 111)
        .curve(1038, 117, 1059, 112, 1048, 128)
        .curve(1013, 171, 1043, 173, 1069, 137);
    t.start(1106, 73).curve(1079, 122, 1042, 188, 1102, 150);
    t.start(1067, 101).line(1119, 100);
    t.start(1151, 119)
        .curve(1135, 93, 1086, 152, 1108, 161)
        .curve(1122, 166, 1143, 136, 1151, 119)
        .curve(1108, 199, 1178, 149, 1214, 82)
        .curve(1243, 26, 1199, 60, 1176, 124)
        .curve(1164, 156, 1174, 166, 1198, 153);
    t.path
}

pub(super) fn underline() -> Vec<PathElement> {
    let mut t = Tubing::new(596);
    t.start(1198, 153)
        .curve(1223, 141, 1214, 178, 1163, 194)
        .curve(1049, 232, 727, 155, 664, 232);
    t.path
}
