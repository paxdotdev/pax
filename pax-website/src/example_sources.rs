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

// Each stem opens the actual template next to its Rust implementation.
// List shared templates, helpers and shaders separately after the pairs.
macro_rules! sources {
    ($dir:literal, [$($stem:literal),+ $(,)?] $(, $detail:literal)* $(,)?) => {
        $crate::example_sources::sources!($dir,
            $(concat!($stem, ".pax"), concat!($stem, ".rs"),)+
            $($detail,)*
        )
    };
    ($dir:literal, $($file:expr),+ $(,)?) => {
        vec![$($crate::example_sources::source($file, include_str!(concat!($dir, $file)))),+]
    };
}

pub(crate) use sources;

#[cfg(test)]
pub(crate) fn assert_paired_tabs(files: &[ExampleSource]) {
    assert_eq!(files[0].language, "pax");
    assert_eq!(files[1].language, "rust");
    for (i, file) in files.iter().enumerate() {
        let Some(stem) = file.label.strip_suffix(".pax") else {
            continue;
        };
        let rust = format!("{stem}.rs");
        if i == 0 || files.iter().any(|f| f.label == rust) {
            assert_eq!(files[i + 1].label, rust);
            assert!(files[i + 1].code.contains(file.label.as_str()), "{rust}");
        }
    }
}
