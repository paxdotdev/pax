use super::Command;
use pax_kit::{PathElement, Size};

struct Paragraph {
    space: f64,
    ascent: f64,
    line: f64,
    words: &'static [Word],
}

struct Word {
    advance: f64,
    glyphs: &'static [(f64, usize)],
}

include!("paper_ink_data.rs");

pub(crate) struct Print {
    pub title_size: f64,
    pub subtitle_size: f64,
    pub top: f64,
    pub subtitle: f64,
    pub bottom: f64,
    pub ink: Vec<PathElement>,
}

impl Print {
    pub fn layout(width: f64, height: f64, draw: bool) -> Self {
        let mobile = width < 900.;
        let margin = if mobile { 24. } else { (width * 0.06).round() };
        let column = (width - 2. * margin).max(1.);
        let title_size = if mobile {
            (width * 0.103).clamp(30., 58.)
        } else {
            (width * 0.068).min(height * 0.122).clamp(48., 148.)
        }
        .round();
        // Fit the full line when possible. On the narrowest screens allow
        // two lines rather than shrinking the subheading below 18px.
        let subtitle_size = if mobile {
            let heading = &PRINT[1];
            let ems = heading.words.iter().map(|word| word.advance).sum::<f64>()
                + heading.space * (heading.words.len() - 1) as f64;
            let fit = ((column - 1.) / ems).floor();
            if fit >= 18. {
                fit.min(30.)
            } else {
                24.
            }
        } else {
            (width * 0.029).clamp(32., 51.).round()
        };
        let gap = if mobile {
            17.
        } else {
            (height * 0.031).clamp(18., 36.).round()
        };
        let top = if draw {
            (height * 0.075).clamp(24., 112.)
        } else {
            (height * 0.13).clamp(76., 158.)
        }
        .round();
        let mut ink = Vec::new();
        let mut y = top;
        let mut paragraph = |index: usize, size: f64, after: f64| {
            let block = &PRINT[index];
            let line = (block.line * size).round();
            let start = y;
            let mut x = 0.;
            for word in block.words {
                let space = if x == 0. { 0. } else { block.space * size };
                let w = word.advance * size;
                if x > 0. && x + space + w > column {
                    y += line;
                    x = 0.;
                } else {
                    x += space;
                }
                if draw {
                    let baseline = y + block.ascent * size;
                    for &(offset, id) in word.glyphs {
                        let dx = margin + x + offset * size;
                        for command in INK[id] {
                            command.append_mapped(
                                &mut ink,
                                |v| Size::Pixels((dx + v * size).into()),
                                |v| Size::Pixels((baseline + v * size).into()),
                            );
                        }
                    }
                }
                x += w;
            }
            y += line + after;
            start
        };
        paragraph(0, title_size, (gap * 0.5).round());
        let subtitle = paragraph(1, subtitle_size, gap);
        Self {
            title_size,
            subtitle_size,
            top,
            subtitle,
            bottom: y,
            ink,
        }
    }
}
