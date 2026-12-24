use crate::device_carousel::DevicePose;
use circuit_board::circuit_logo::CircuitLogo;
use pax_kit::*;

#[pax]
#[has_helpers]
#[file("showcase_device.pax")]
pub struct ShowcaseDevice {
    pub pose: Property<DevicePose>,
    pub body_width: Property<f64>,
    pub body_height: Property<f64>,
    pub facing: Property<bool>,
    pub model: Property<String>,
    pub inset: Property<f64>,
    pub radius: Property<f64>,
    pub depth: Property<f64>,
    pub route: Property<String>,
    pub deck: Property<String>,
    pub video: Property<String>,
    pub poster: Property<String>,
    pub contain: Property<bool>,
    pub matte: Property<Color>,
    pub animate: Property<bool>,
    pub playing: Property<bool>,
}

impl ShowcaseDevice {
    pub fn mount(&mut self, _: &NodeContext) {
        self.bind_body();
    }

    fn bind_body(&self) {
        // The pose changes on every turn. Only resize the body and its
        // descendants when the model dimensions actually change.
        self.body_width.replace_with(self.pose_field(|p| p.width));
        self.body_height.replace_with(self.pose_field(|p| p.height));
        self.facing.replace_with(self.pose_field(|p| p.front));
    }

    fn pose_field<T: pax_kit::api::properties::PropertyValue + PartialEq>(
        &self,
        field: fn(&DevicePose) -> T,
    ) -> LocalProperty<T> {
        let pose = self.pose.local();
        let deps = [pose.untyped()];
        LocalProperty::computed_with_cutoff(move || pose.read(field), &deps, PartialEq::eq)
    }
}

#[helpers]
impl ShowcaseDevice {
    // Use one closed contour so the extrusion produces continuous beveled
    // sidewalls. Keep the radius in local pixels on all four corners.
    pub fn outline(radius: f64) -> Vec<PathElement> {
        use PathElement::{Close, Cubic, Line, Point};
        let near = |n: f64| Size::Pixels(n.into());
        let far = |n: f64| Size::Combined((-n).into(), 100.into());
        let (a, b, r, s) = (near(0.), far(0.), near(radius), far(radius));
        let (u, v) = (near(radius * 0.447715), far(radius * 0.447715));
        vec![
            Point(r, a),
            Line,
            Point(s, a),
            Cubic(v, a, b, u),
            Point(b, r),
            Line,
            Point(b, s),
            Cubic(b, v, v, b),
            Point(s, b),
            Line,
            Point(r, b),
            Cubic(u, b, a, v),
            Point(a, s),
            Line,
            Point(a, r),
            Cubic(a, u, u, a),
            Point(r, a),
            Close,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_kit::api::properties::{drain_effects, PropertyGraph};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn rotating_and_flipping_a_device_preserves_its_layout_until_resize() {
        let graph = PropertyGraph::new(|| {});
        let _graph = graph.enter();
        let device = ShowcaseDevice::default();
        let mut pose = DevicePose {
            visible: true,
            front: true,
            width: 416.,
            height: 870.,
            ..Default::default()
        };
        device.pose.set(pose.clone());
        device.bind_body();

        let layouts = Rc::new(Cell::new(0));
        let count = layouts.clone();
        let width = device.body_width.local();
        let height = device.body_height.local();
        let deps = [width.untyped(), height.untyped()];
        let area = LocalProperty::computed(
            move || {
                count.set(count.get() + 1);
                width.get() * height.get()
            },
            &deps,
        );
        drain_effects(1000);
        assert_eq!(area.get(), 416. * 870.);
        assert!(device.facing.get());
        for angle in [35., 87., 91., 155., 91., 89.] {
            pose.yaw = angle;
            pose.front = angle < 90.;
            device.pose.set(pose.clone());
            // A frame imports shared writes before settling local cutoffs.
            graph.import();
            drain_effects(1000);
            assert_eq!(device.facing.get(), pose.front);
            assert_eq!(area.get(), 416. * 870.);
        }
        assert_eq!(layouts.get(), 1);

        pose.width = 412.;
        pose.height = 910.;
        device.pose.set(pose);
        graph.import();
        drain_effects(1000);
        assert_eq!(area.get(), 412. * 910.);
        assert_eq!(layouts.get(), 2);
    }
}
