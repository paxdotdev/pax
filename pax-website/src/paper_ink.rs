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
    linked: bool,
    join: bool,
    glyphs: &'static [(f64, usize)],
}

include!("paper_ink_data.rs");

pub(crate) struct Print {
    pub title_size: f64,
    pub body_size: f64,
    pub top: f64,
    pub lead: f64,
    pub body: f64,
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
        let body_size = if mobile {
            (width * 0.044).clamp(17., 22.)
        } else {
            (width * 0.018).clamp(20., 32.)
        }
        .round();
        let gap = if mobile {
            17.
        } else {
            (height * 0.031).clamp(18., 36.).round()
        };
        let top = (height * 0.13).clamp(76., 158.).round();
        let mut ink = Vec::new();
        let mut y = top;
        let mut paragraph = |index: usize, size: f64| {
            let block = &PRINT[index];
            let line = (block.line * size).round();
            let start = y;
            let mut x = 0.;
            for (i, word) in block.words.iter().enumerate() {
                let space = if x == 0. || word.join {
                    0.
                } else {
                    block.space * size
                };
                let w = word.advance * size;
                let punctuation = block
                    .words
                    .get(i + 1)
                    .filter(|n| n.join)
                    .map_or(0., |n| n.advance * size);
                if x > 0. && !word.join && x + space + w + punctuation > column {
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
                    if word.linked {
                        let left = if x > 0. && block.words[i - 1].linked {
                            x - space
                        } else {
                            x
                        };
                        let px = |v: f64| Size::Pixels(v.into());
                        let point =
                            |u, v: f64| PathElement::Point(px(margin + u), px(baseline + v * size));
                        ink.extend([
                            point(left, 0.09),
                            PathElement::Line,
                            point(x + w, 0.09),
                            PathElement::Line,
                            point(x + w, 0.158),
                            PathElement::Line,
                            point(left, 0.158),
                            PathElement::Close,
                        ]);
                    }
                }
                x += w;
            }
            y += line + gap;
            start
        };
        paragraph(0, title_size);
        let lead = paragraph(1, body_size);
        let body = paragraph(2, body_size);
        Self {
            title_size,
            body_size,
            top,
            lead,
            body,
            bottom: y,
            ink,
        }
    }
}
