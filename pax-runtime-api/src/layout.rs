//! Layout units, axes, and common properties shared by renderable nodes.

use super::*;

/// A spatial size value that can be either a concrete pixel value like `25px`, a percent of parent bounds like `50%`,
/// or an additive/subtractive combination of the two like `(100% - 10px)`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Hash)]
#[serde(crate = "crate::serde")]
pub enum Size {
    /// Concrete pixel length, such as `25px`.
    Pixels(Numeric),
    /// Percent length relative to the relevant parent bound, such as `50%`.
    Percent(Numeric),
    /// Additive pixel and percent components, such as `100% - 10px`.
    Combined(Numeric, Numeric),
}

impl Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Size::Pixels(val) => write!(f, "{}px", val),
            Size::Percent(val) => write!(f, "{}%", val),
            Size::Combined(pix, per) => write!(f, "{}px + {}%", pix, per),
        }
    }
}

impl Neg for Size {
    type Output = Size;
    fn neg(self) -> Self::Output {
        match self {
            Size::Pixels(pix) => Size::Pixels(-pix),
            Size::Percent(per) => Size::Percent(-per),
            Size::Combined(pix, per) => Size::Combined(-pix, -per),
        }
    }
}

impl Add for Size {
    type Output = Size;
    fn add(self, rhs: Self) -> Self::Output {
        let mut pixel_component: Numeric = Default::default();
        let mut percent_component: Numeric = Default::default();

        [self, rhs].iter().for_each(|size| match size {
            Size::Pixels(s) => pixel_component = pixel_component + *s,
            Size::Percent(s) => percent_component = percent_component + *s,
            Size::Combined(s0, s1) => {
                pixel_component = pixel_component + *s0;
                percent_component = percent_component + *s1;
            }
        });

        Size::Combined(pixel_component, percent_component)
    }
}

impl Add<Percent> for Size {
    type Output = Size;
    fn add(self, rhs: Percent) -> Self::Output {
        self + Size::Percent(rhs.0)
    }
}

impl Sub<Percent> for Size {
    type Output = Size;
    fn sub(self, rhs: Percent) -> Self::Output {
        self - Size::Percent(rhs.0)
    }
}

impl Add<Size> for Percent {
    type Output = Size;
    fn add(self, rhs: Size) -> Self::Output {
        Size::Percent(self.0) + rhs
    }
}

impl Sub<Size> for Percent {
    type Output = Size;
    fn sub(self, rhs: Size) -> Self::Output {
        Size::Percent(self.0) - rhs
    }
}

impl Sub for Size {
    type Output = Size;
    fn sub(self, rhs: Self) -> Self::Output {
        let mut pixel_component: Numeric = Default::default();
        let mut percent_component: Numeric = Default::default();

        let sizes = [(self, 1), (rhs, -1)];
        for (size, multiplier) in sizes.iter() {
            match size {
                Size::Pixels(s) => {
                    pixel_component = pixel_component + *s * Numeric::from(*multiplier)
                }
                Size::Percent(s) => {
                    percent_component = percent_component + *s * Numeric::from(*multiplier)
                }
                Size::Combined(s0, s1) => {
                    pixel_component = pixel_component + *s0 * Numeric::from(*multiplier);
                    percent_component = percent_component + *s1 * Numeric::from(*multiplier);
                }
            }
        }

        Size::Combined(pixel_component, percent_component)
    }
}

impl Size {
    #[allow(non_snake_case)]
    /// Returns a zero-pixel size.
    pub fn ZERO() -> Self {
        Size::Pixels(Numeric::F64(0.0))
    }

    /// Returns the wrapped percent value normalized as a float, such that 100% => 1.0.
    /// Panics if wrapped type is not a percentage.
    pub fn expect_percent(&self) -> f64 {
        match &self {
            Size::Percent(val) => val.to_float() / 100.0,
            Size::Pixels(val) => {
                log::warn!("Percentage value expected but stored value was pixel.");
                val.to_float() / 100.0
            }
            Size::Combined(_, percent) => {
                log::warn!("Percentage value expected but stored value was a combination.");
                percent.to_float() / 100.0
            }
        }
    }

    /// Returns the pixel value
    /// Panics if wrapped type is not pixels.
    pub fn expect_pixels(&self) -> Numeric {
        match &self {
            Size::Pixels(val) => val.clone(),
            Size::Percent(val) => {
                log::warn!("Pixel value expected but stored value was percentage.");
                val.clone()
            }
            Size::Combined(pixels, _) => {
                log::warn!("Pixel value expected but stored value was a combination.");
                pixels.clone()
            }
        }
    }
}

/// Model of 2D cartesian axes, used to disambiguate calculations that depend on axis direction (e.g. width vs height)
#[derive(Clone, Copy)]
pub enum Axis {
    /// Horizontal axis.
    X,
    /// Vertical axis.
    Y,
}

/// Controls whether a node participates in parent layout measurement.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq, Hash)]
#[serde(crate = "crate::serde")]
pub enum LayoutRole {
    /// Normal layout behavior. The node contributes to parent hulls, autosize, and flow.
    #[default]
    Default,
    /// Parent-local positioning that does not contribute to parent hulls, autosize, or flow.
    ///
    /// `Breakout` remains in the normal render, hit-test, scroll, and clipping trees; it does
    /// not portal above ancestor frames, masks, or scrollers.
    Breakout,
}

impl Interpolatable for LayoutRole {}
impl HelperFunctions for LayoutRole {}

/// Declares whether wheel handlers in a subtree may cancel native scrolling.
///
/// On web, `Cancellable` installs blocking listeners only on the subtree's hit
/// surfaces. A handler must still call `Event::prevent_default()` to consume an
/// event. This does not capture touch input or stop Pax event propagation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq, Hash)]
#[serde(crate = "crate::serde")]
pub enum WheelEvents {
    /// Do not introduce a cancellable region. An enclosing cancellable scope
    /// or mount-wide web policy may still allow default prevention.
    #[default]
    Passive,
    /// Allow wheel handlers to prevent the native default in this subtree.
    Cancellable,
}

impl Interpolatable for WheelEvents {}
impl HelperFunctions for WheelEvents {}

impl Size {
    /// Evaluate a Size in the context of `bounds` and a target `axis`.
    /// Returns a `Pixel` value as a simple f64; calculates `Percent` with respect to `bounds` & `axis`
    pub fn evaluate(&self, bounds: (f64, f64), axis: Axis) -> f64 {
        let target_bound = match axis {
            Axis::X => bounds.0,
            Axis::Y => bounds.1,
        };
        match &self {
            Size::Pixels(num) => num.to_float(),
            Size::Percent(num) => target_bound * (num.to_float() / 100.0),
            Size::Combined(pixel_component, percent_component) => {
                //first calc percent, then add pixel
                (target_bound * (percent_component.to_float() / 100.0)) + pixel_component.to_float()
            }
        }
    }
}

// Compiler-facing metadata for one common property.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CommonProperty {
    // Compiler-facing property name.
    name: String,
    // Compiler-facing type spelling.
    property_type: String,
    // Whether the property may be omitted without falling back to a concrete runtime value.
    optional: bool,
}

/// Properties shared by every renderable Pax node.
/// Spatial fields are available with the default-off `3d` feature.
///
/// Each property here is special-cased by the compiler when parsing element properties,
/// for example `<SomeElement width={...} />`.
#[derive(Debug, Default, Clone)]
pub struct CommonProperties {
    /// Optional stable node identifier.
    pub id: LocalProperty<Option<String>>,
    /// Horizontal layout position in the parent. Percentages also infer an
    /// anchor unless `anchor_x` is explicit. Overrides this axis of `position`.
    pub x: LocalProperty<Option<Size>>,
    /// Vertical layout position in the parent. Percentages also infer an
    /// anchor unless `anchor_y` is explicit. Overrides this axis of `position`.
    pub y: LocalProperty<Option<Size>>,
    /// Symmetric inner spacing applied to this node's child layout area on the x axis.
    pub padding_x: LocalProperty<Option<Size>>,
    /// Symmetric inner spacing applied to this node's child layout area on the y axis.
    pub padding_y: LocalProperty<Option<Size>>,
    /// Horizontal extent.
    pub width: LocalProperty<Option<Size>>,
    /// Vertical extent.
    pub height: LocalProperty<Option<Size>>,
    /// Horizontal transform origin, relative to the node's own bounds.
    pub anchor_x: LocalProperty<Option<Size>>,
    /// Vertical transform origin, relative to the node's own bounds.
    pub anchor_y: LocalProperty<Option<Size>>,
    /// Horizontal scale coefficient.
    // TODO: change scale to Percent (can't be px).
    pub scale_x: LocalProperty<Option<Size>>,
    /// Vertical scale coefficient.
    pub scale_y: LocalProperty<Option<Size>>,
    /// Horizontal skew.
    pub skew_x: LocalProperty<Option<Rotation>>,
    /// Vertical skew.
    pub skew_y: LocalProperty<Option<Rotation>>,
    /// Rotation around the z axis.
    pub rotate: LocalProperty<Option<Rotation>>,
    /// Rotation around the local x axis, in addition to `rotate`. Defaults to zero.
    #[cfg(feature = "3d")]
    pub rotate_x: LocalProperty<Option<Rotation>>,
    /// Rotation around the local y axis, in addition to `rotate`. Defaults to zero.
    #[cfg(feature = "3d")]
    pub rotate_y: LocalProperty<Option<Rotation>>,
    /// Position along the parent's z axis in logical pixels. Positive values
    /// move toward the default viewer when the parent is unrotated. Percent depth
    /// is unsupported. Defaults to zero; does not introduce depth-based flow
    /// layout. Overrides this axis of the `position=[x, y, z]` shorthand.
    pub z: LocalProperty<Option<Depth>>,
    /// Full composed 2D transform, applied in the node’s local plane.
    pub transform: LocalProperty<Option<Transform2D>>,
    /// Opacity of this node's subtree. WGPU and Vello CPU compose each canvas
    /// portion before fading it; live native surfaces currently fade separately.
    pub opacity: LocalProperty<Option<Opacity>>,
    /// Controls whether this node participates in parent layout measurement and flow.
    pub layout_role: LocalProperty<Option<LayoutRole>>,
    /// Wheel cancellation capability for this node's event subtree.
    pub wheel_events: LocalProperty<Option<WheelEvents>>,
    /// Allows a node to render outside an ancestor clipping frame.
    pub unclippable: LocalProperty<Option<bool>>,
    // Internal hit-testing override, used by generated components and tooling.
    pub _raycastable: LocalProperty<Option<bool>>,
    // Internal suspension flag used by runtime/designtime systems.
    pub _suspended: LocalProperty<Option<bool>>,
}

// Scope construction and slot identity must agree even when a component
// shadows a common name. Destructuring makes additions to the struct exhaustive.
macro_rules! common_scope {
    ($($(#[$attr:meta])* $field:ident,)*) => {
        // Exposes common properties as PAXEL variables for generated scopes.
        pub fn retrieve_property_scope(&self) -> HashMap<String, Variable> {
            let Self { $($(#[$attr])* $field,)* } = self;
            HashMap::from([$(
                $(#[$attr])*
                (stringify!($field).to_owned(), Variable::new_from_common_property($field.clone())),
            )*])
        }

        /// Checks a merged scope entry without constructing another variable map.
        #[doc(hidden)]
        pub fn is_common_slot(&self, name: &str, variable: &Variable) -> bool {
            let slot = match name {
                $($(#[$attr])* stringify!($field) => self.$field.untyped(),)*
                _ => return false,
            };
            slot.get_id() == variable.get_untyped_property().get_id()
        }
    };
}

impl CommonProperties {
    // Returns default Rust expressions for compiler-generated common-property initialization.
    pub fn get_default_properties_literal() -> Vec<(String, String)> {
        Self::get_property_identifiers()
            .iter()
            .map(|id| {
                if id.0 == "transform" {
                    (
                        id.0.to_string(),
                        "Transform2D::default_wrapped()".to_string(),
                    )
                } else {
                    (id.0.to_string(), "Default::default()".to_string())
                }
            })
            .collect()
    }

    // Returns common-property names paired with compiler-facing type spellings.
    pub fn get_property_identifiers() -> Vec<(String, String)> {
        COMMON_PROPERTIES_TYPE
            .iter()
            .map(|(c, t)| (c.to_string(), t.to_string()))
            .collect()
    }

    // Returns common-property metadata in a form consumed by compiler codegen.
    pub fn get_as_common_property() -> Vec<CommonProperty> {
        Self::get_property_identifiers()
            .iter()
            .map(|id| CommonProperty {
                name: id.0.to_string(),
                property_type: id.1.to_string(),
                optional: (id.0 == "transform" || id.0 == "width" || id.0 == "height"),
            })
            .collect()
    }

    common_scope! {
        id,
        x,
        y,
        padding_x,
        padding_y,
        width,
        height,
        anchor_x,
        anchor_y,
        scale_x,
        scale_y,
        skew_x,
        skew_y,
        rotate,
        #[cfg(feature = "3d")]
        rotate_x,
        #[cfg(feature = "3d")]
        rotate_y,
        z,
        transform,
        opacity,
        layout_role,
        wheel_events,
        unclippable,
        _raycastable,
        _suspended,
    }
}

impl Into<Rotation> for Size {
    fn into(self) -> Rotation {
        if let Size::Percent(pix) = self {
            Rotation::Percent(pix)
        } else {
            panic!("Tried to coerce a pixel value into a rotation value; try `%` or `rad` instead of `px`.")
        }
    }
}

impl Size {
    /// Resolves this size against a parent extent in pixels.
    pub fn get_pixels(&self, parent: f64) -> f64 {
        match &self {
            Self::Pixels(p) => p.to_float(),
            Self::Percent(p) => parent * (p.to_float() / 100.0),
            Self::Combined(pix, per) => (parent * (per.to_float() / 100.0)) + pix.to_float(),
        }
    }
}

impl Interpolatable for Size {
    fn interpolate(&self, other: &Self, t: f64) -> Self {
        fn components(size: &Size) -> (Numeric, Numeric) {
            match size {
                Size::Pixels(pixels) => (*pixels, Numeric::F64(0.0)),
                Size::Percent(percent) => (Numeric::F64(0.0), *percent),
                Size::Combined(pixels, percent) => (*pixels, *percent),
            }
        }

        fn from_components(pixels: Numeric, percent: Numeric) -> Size {
            let has_pixels = pixels.to_float().abs() > f64::EPSILON;
            let has_percent = percent.to_float().abs() > f64::EPSILON;
            match (has_pixels, has_percent) {
                (true, true) => Size::Combined(pixels, percent),
                (true, false) => Size::Pixels(pixels),
                (false, true) => Size::Percent(percent),
                (false, false) => Size::Pixels(Numeric::F64(0.0)),
            }
        }

        let (self_pixels, self_percent) = components(self);
        let (other_pixels, other_percent) = components(other);
        let t = Numeric::F64(t);

        from_components(
            self_pixels + ((other_pixels - self_pixels) * t),
            self_percent + ((other_percent - self_percent) * t),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_property_scope_matches_target_capability() {
        let scope = CommonProperties::default().retrieve_property_scope();
        for name in ["rotate_x", "rotate_y"] {
            assert_eq!(scope.contains_key(name), cfg!(feature = "3d"));
        }
        assert!(scope.contains_key("z"));
        assert!(!scope.contains_key("translate_z"));
        assert!(scope.contains_key("rotate"));
        println!(
            "3d={} CommonProperties={} bytes",
            cfg!(feature = "3d"),
            std::mem::size_of::<CommonProperties>()
        );
    }

    #[test]
    fn common_scope_tracks_slots_even_when_names_are_shadowed_or_rebound() {
        let mut common = CommonProperties::default();
        let scope = common.retrieve_property_scope();
        for (name, variable) in &scope {
            assert!(common.is_common_slot(name, variable), "{name}");
        }
        let alias = Variable::new_from_typed_property(common.x.clone());
        assert!(common.is_common_slot("x", &alias));
        assert!(!common.is_common_slot("other", &alias));
        assert!(!common.is_common_slot("x", &scope["y"]));
        common.x = common.y.clone();
        assert!(!common.is_common_slot("x", &alias));
        assert!(common.is_common_slot("x", &scope["y"]));
    }

    #[test]
    fn size_interpolation_blends_pixel_and_percent_components() {
        let start = Size::Pixels(0.into());
        let end = Size::Percent(100.into());
        let midpoint = start.interpolate(&end, 0.5);

        assert!((midpoint.get_pixels(200.0) - 100.0).abs() < 0.0001);
    }

    #[test]
    fn size_interpolation_can_settle_from_percent_offset_to_pixel_base() {
        let start = Size::Combined(0.into(), 100.into());
        let end = Size::Pixels(0.into());

        assert!((start.interpolate(&end, 0.5).get_pixels(200.0) - 100.0).abs() < 0.0001);
        assert!(start.interpolate(&end, 1.0).get_pixels(200.0).abs() < 0.0001);
    }
}

impl Default for Size {
    fn default() -> Self {
        Self::Percent(Numeric::F64(100.0))
    }
}

impl Mul for Size {
    type Output = Size;

    fn mul(self, rhs: Self) -> Self::Output {
        match self {
            Size::Pixels(pix0) => {
                match rhs {
                    //multiplying two pixel values adds them,
                    //in the sense of multiplying two affine translations.
                    //this might be wildly unexpected in some cases, so keep an eye on this and
                    //revisit whether to support Percent values in anchor calcs (could rescind)
                    Size::Pixels(pix1) => Size::Pixels(pix0 + pix1),
                    Size::Percent(per1) => Size::Pixels(pix0 * per1),
                    Size::Combined(pix1, per1) => Size::Pixels((pix0 * per1) + pix0 + pix1),
                }
            }
            Size::Percent(per0) => match rhs {
                Size::Pixels(pix1) => Size::Pixels(per0 * pix1),
                Size::Percent(per1) => Size::Percent(per0 * per1),
                Size::Combined(pix1, per1) => Size::Pixels((per0 * pix1) + (per0 * per1)),
            },
            Size::Combined(pix0, per0) => match rhs {
                Size::Pixels(pix1) => Size::Pixels((pix0 * per0) + pix1),
                Size::Percent(per1) => Size::Percent(pix0 * per0 * per1),
                Size::Combined(pix1, per1) => Size::Pixels((pix0 * per0) + (pix1 * per1)),
            },
        }
    }
}
