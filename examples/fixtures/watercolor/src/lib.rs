use pax_kit::*;
extern crate self as watercolor;

mod lettering;
pub mod wash;
pub use wash::Wash;

#[cfg(feature = "demo")]
pub mod study;
#[cfg(feature = "demo")]
pub use study::Study;
#[cfg(feature = "demo")]
pax_kit::runnable! { root: crate::study::Study }

/// A watercolor title on a transparent surface. The caller supplies the paper
/// beneath it and owns the playhead, including reversals and reduced motion.
#[pax]
#[file("confluence.pax")]
pub struct Confluence {
    /// From blank paper (0) through lettering to the settled wash (1).
    pub progress: Property<f64>,
    pub light_mode: Property<bool>,
    /// Restack the words and paint reservoirs for a tall surface.
    pub portrait: Property<bool>,
    /// Isolate the initial pigment study.
    pub single: Property<bool>,
    /// Show the wash without the cutout.
    pub hide_lettering: Property<bool>,
    pub _strokes: Property<Vec<PathElement>>,
}

impl Confluence {
    pub fn mount(&mut self, ctx: &NodeContext) {
        let progress = self.progress.local();
        let portrait = self.portrait.local();
        let single = self.single.local();
        let hidden = self.hide_lettering.local();
        let bounds = ctx.bounds_self.clone();
        let deps = [
            progress.untyped(),
            portrait.untyped(),
            single.untyped(),
            hidden.untyped(),
            bounds.untyped(),
        ];
        let pen = lettering::Pen::new();
        self._strokes.replace_with(LocalProperty::computed(
            move || {
                if single.get() || hidden.get() {
                    Vec::new()
                } else {
                    pen.draw(progress.get(), portrait.get(), bounds.get())
                }
            },
            &deps,
        ));
    }
}
