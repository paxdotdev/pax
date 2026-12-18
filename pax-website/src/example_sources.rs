use pax_kit::ExampleSource;

pub(crate) fn source(label: &str, code: &str) -> ExampleSource {
    let language = match label.rsplit_once('.') {
        Some((_, "rs")) => "rust",
        Some((_, extension)) => extension,
        None => "text",
    };
    ExampleSource {
        label: label.into(),
        language: language.into(),
        code: code.into(),
    }
}

// Tabs show the visible UI and its behavior, then a few details worth exploring.
// Keep each file intact; omit launchers, generated data and supporting scaffolding.
macro_rules! sources {
    ($dir:literal, $($file:literal),+ $(,)?) => {
        vec![$($crate::example_sources::source($file, include_str!(concat!($dir, $file)))),+]
    };
}

pub(crate) use sources;
