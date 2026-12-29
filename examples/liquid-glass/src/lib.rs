use pax_kit::*;

pax_kit::runnable! { root: crate::Example }

#[pax]
#[file("sunset.pax")]
pub struct Sunset {
    pub sun_fraction: Property<f64>,
}

#[pax]
#[file("glass_strip.pax")]
pub struct GlassStrip {
    pub glass: Property<bool>,
    pub variant: Property<LiquidGlassVariant>,
}

#[pax]
#[file("glass_chart.pax")]
pub struct GlassChart {
    pub glass: Property<bool>,
}

#[pax]
#[custom(Default)]
#[file("lib.pax")]
pub struct Example {
    pub sun_fraction: Property<f64>,
    pub glass: Property<bool>,
    pub tinted: Property<bool>,
    pub chart: Property<bool>,
    pub browser: Property<bool>,
}

impl Default for Example {
    fn default() -> Self {
        Self {
            sun_fraction: Property::new(0.5),
            glass: Property::new(true),
            tinted: Property::new(false),
            chart: Property::new(false),
            browser: Property::new(false),
        }
    }
}

impl Example {
    pub fn toggle_chart(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.chart.set(!self.chart.get());
    }

    pub fn toggle_browser(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.browser.set(!self.browser.get());
    }

    pub fn toggle_glass(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.glass.set(!self.glass.get());
    }

    pub fn toggle_tint(&mut self, _: &NodeContext, _: Event<ButtonClick>) {
        self.tinted.set(!self.glass.get() || !self.tinted.get());
        self.glass.set(true);
    }
}
