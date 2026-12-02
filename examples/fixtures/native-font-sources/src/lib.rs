use pax_kit::*;

pax_kit::runnable! { root: crate::FontSamples }

#[pax]
#[file("lib.pax")]
pub struct FontSamples {
    pub light: Property<Font>,
    pub bold_italic: Property<Font>,
}

impl FontSamples {
    pub fn mount(&mut self, _: &NodeContext) {
        let url = "https://fonts.googleapis.com/css2?family=Source+Sans+3:ital,wght@0,300;1,700&display=swap";
        self.light.set(Font::Web(
            "Source Sans 3".into(),
            url.into(),
            FontStyle::Normal,
            FontWeight::Light,
        ));
        self.bold_italic.set(Font::Web(
            "Source Sans 3".into(),
            url.into(),
            FontStyle::Italic,
            FontWeight::Bold,
        ));
    }
}
