//! Selection of packaged desktop font faces at the native message boundary.
#[cfg(any(test, target_os = "linux", target_os = "windows"))]
use pax_message::{
    FontPatch, FontStyleMessage, FontWeightMessage, NativeMessage, TextStyleMessage,
};

/// One compiler-verified face in this cartridge's native resource inventory.
pub struct BundledFontFace {
    pub family: &'static str,
    pub source: &'static str,
    pub style: &'static str,
    pub weight: [u16; 2],
    pub asset: &'static str,
}

#[cfg(any(test, target_os = "linux", target_os = "windows"))]
fn select(faces: &[BundledFontFace], style: &mut Option<TextStyleMessage>) -> Result<(), String> {
    let Some(FontPatch::Web(font)) = style.as_mut().and_then(|s| s.font.as_mut()) else {
        return Ok(());
    };
    let Some(url) = font.url.as_deref() else {
        return Ok(());
    };
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Ok(());
    }
    let family = font.family.as_deref().unwrap_or("");
    let style = match font.style.as_ref().unwrap_or(&FontStyleMessage::Normal) {
        FontStyleMessage::Normal => "normal",
        FontStyleMessage::Italic => "italic",
        FontStyleMessage::Oblique => "oblique",
    };
    use FontWeightMessage::*;
    let weight = match font.weight.as_ref().unwrap_or(&Normal) {
        Thin => 100,
        ExtraLight => 200,
        Light => 300,
        Normal => 400,
        Medium => 500,
        SemiBold => 600,
        Bold => 700,
        ExtraBold => 800,
        Black => 900,
    };
    let face = faces.iter().find(|face| {
        face.family == family
            && face.source == url
            && face.style == style
            && (face.weight[0]..=face.weight[1]).contains(&weight)
    }).ok_or_else(|| format!(
        "Missing packaged native font face {family} ({style} {weight}) from {url}. \
         Include that face in the source or declare its URL in [[package.metadata.pax.fonts]] and rebuild."
    ))?;
    font.url = Some(face.asset.into());
    Ok(())
}

#[cfg(any(test, target_os = "linux", target_os = "windows"))]
pub(super) fn resolve(
    messages: &mut [NativeMessage],
    faces: &[BundledFontFace],
) -> Result<(), String> {
    for msg in messages {
        match msg {
            NativeMessage::TextUpdate(p) | NativeMessage::TextMeasure(p) => {
                select(faces, &mut p.style)?;
                select(faces, &mut p.style_link)?;
            }
            NativeMessage::TextboxUpdate(p) => select(faces, &mut p.style)?,
            NativeMessage::ButtonUpdate(p) => select(faces, &mut p.style)?,
            NativeMessage::RadioListUpdate(p) => select(faces, &mut p.style)?,
            NativeMessage::DropdownUpdate(p) => select(faces, &mut p.style)?,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pax_message::{TextPatch, WebFontMessage};

    const SOURCE: &str = "https://example.org/faces.css";

    fn style(
        url: &str,
        style: FontStyleMessage,
        weight: FontWeightMessage,
    ) -> Option<TextStyleMessage> {
        Some(TextStyleMessage {
            font: Some(FontPatch::Web(WebFontMessage {
                family: Some("Test".into()),
                url: Some(url.into()),
                style: Some(style),
                weight: Some(weight),
            })),
            ..Default::default()
        })
    }

    fn url(style: &Option<TextStyleMessage>) -> &str {
        let Some(FontPatch::Web(font)) = style.as_ref().and_then(|s| s.font.as_ref()) else {
            panic!("expected a web font")
        };
        font.url.as_deref().unwrap()
    }

    #[test]
    fn resolves_text_and_link_against_the_current_cartridge() {
        let faces = [
            BundledFontFace {
                family: "Test",
                source: SOURCE,
                style: "normal",
                weight: [100, 400],
                asset: "fonts/light.ttf",
            },
            BundledFontFace {
                family: "Test",
                source: SOURCE,
                style: "italic",
                weight: [700, 700],
                asset: "fonts/bold-italic.otf",
            },
        ];
        let patch = TextPatch {
            style: style(SOURCE, FontStyleMessage::Normal, FontWeightMessage::Light),
            style_link: style(SOURCE, FontStyleMessage::Italic, FontWeightMessage::Bold),
            ..Default::default()
        };
        let mut messages = [NativeMessage::TextUpdate(patch.clone())];
        resolve(&mut messages, &faces).unwrap();
        let NativeMessage::TextUpdate(p) = &messages[0] else {
            unreachable!()
        };
        assert_eq!(url(&p.style), "fonts/light.ttf");
        assert_eq!(url(&p.style_link), "fonts/bold-italic.otf");
        assert!(resolve(&mut [NativeMessage::TextUpdate(patch)], &[])
            .unwrap_err()
            .contains("normal 300"));
    }

    #[test]
    fn system_and_local_sources_keep_their_urls() {
        for original in ["", "assets/MyFont.ttf", "pax-default-fonts/Roboto.ttf"] {
            let mut selected = style(
                original,
                FontStyleMessage::Normal,
                FontWeightMessage::Normal,
            );
            select(&[], &mut selected).unwrap();
            assert_eq!(url(&selected), original);
        }
    }
}
