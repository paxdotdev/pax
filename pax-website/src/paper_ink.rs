use super::Command;
use crate::authoring_section::DemoLayout;
use pax_kit::{PathElement, Size};

struct Paragraph {
    space: f64,
    ascent: f64,
    cap_height: f64,
    line: f64,
    words: &'static [Word],
}

struct Word {
    advance: f64,
    glyphs: &'static [(f64, usize)],
}

include!("paper_ink_data.rs");

impl Paragraph {
    // Match the gap to the actual descenders on the last line, not the
    // typographic line box. This also handles a wrapped subtitle on phones.
    fn last_line_bottom(&self, words: &[Word], size: f64) -> f64 {
        let descent = words
            .iter()
            .flat_map(|word| word.glyphs)
            .flat_map(|&(_, id)| INK[id])
            .map(|cmd| match *cmd {
                Command::Move(_, y)
                | Command::Line(_, y)
                | Command::Quad(_, _, _, y)
                | Command::Cubic(_, _, _, _, _, y) => y,
                Command::Close => 0.,
            })
            .fold(0., f64::max);
        (self.ascent + descent) * size
    }

    fn advance(&self, words: &[Word]) -> f64 {
        words.iter().map(|word| word.advance).sum::<f64>()
            + self.space * words.len().saturating_sub(1) as f64
    }

    fn wrap(&self, ems: f64) -> Vec<&[Word]> {
        let mut lines = Vec::new();
        let mut first = 0;
        let mut x = 0.;
        for (index, word) in self.words.iter().enumerate() {
            if index > first && x + word.advance > ems {
                lines.push(&self.words[first..index]);
                first = index;
                x = 0.;
            }
            x += word.advance + self.space;
        }
        lines.push(&self.words[first..]);
        lines
    }

    fn center_line(
        &self,
        words: &[Word],
        size: f64,
        width: f64,
        baseline: f64,
        ink: &mut Vec<PathElement>,
    ) {
        let mut x = (width - self.advance(words) * size) / 2.;
        for word in words {
            for &(offset, id) in word.glyphs {
                for command in INK[id] {
                    command.append_mapped(
                        ink,
                        |v| Size::Pixels((x + (offset + v) * size).into()),
                        |v| Size::Pixels((baseline + v * size).into()),
                    );
                }
            }
            x += (word.advance + self.space) * size;
        }
    }
}

pub(crate) struct Print {
    pub layout: DemoLayout,
    pub bottom: f64,
    pub title_ink: Vec<PathElement>,
    pub subtitle_ink: Vec<PathElement>,
}

impl Print {
    pub fn layout(width: f64, stage: f64, vertical: bool, draw: bool) -> Self {
        let [heading, subhead] = &PRINT;
        let row = (0.90 * width).min(1320.);
        let card_width = if vertical || !draw {
            (width - 40.).min(612.)
        } else {
            row * 0.53
        }
        .max(1.)
        .round();
        let padding = (card_width * 0.05).clamp(14., 34.).round();
        let column = (card_width - 2. * padding).max(1.);
        // Leave “interactive graphics” together on both the two- and three-line layouts.
        let title_size = (column / if column < 370. { 10.1 } else { 13. })
            .clamp(16., 48.)
            .floor();
        let subtitle_size = (column / (subhead.advance(subhead.words) + 0.25))
            .min(title_size * 0.57)
            .clamp(15., 23.)
            .floor();
        let title_lines = heading.wrap(column / title_size);
        let subtitle_lines = subhead.wrap(column / subtitle_size);
        let title_line = (heading.line * title_size).round();
        let subtitle_line = (subhead.line * subtitle_size).round();
        let title_bottom = title_line * (title_lines.len() - 1) as f64
            + heading.last_line_bottom(title_lines.last().unwrap(), title_size);
        let subtitle_bottom = subtitle_line * (subtitle_lines.len() - 1) as f64
            + subhead.last_line_bottom(subtitle_lines.last().unwrap(), subtitle_size);

        // Measure padding to the ink rather than the Manrope line boxes.
        let inset = padding.max(22.);
        let title_y = (inset - (heading.ascent - heading.cap_height) * title_size).round();
        let gap = (title_size * 0.62).round();
        let subtitle_y = (title_y + title_bottom + gap
            - (subhead.ascent - subhead.cap_height) * subtitle_size)
            .round();
        let card_height = (subtitle_y + subtitle_bottom + inset).ceil();
        let mut layout = DemoLayout {
            card_x: (width - card_width) / 2.,
            card_y: 40.,
            card_width,
            card_height,
            column,
            title_y,
            title_size,
            title_height: title_line * title_lines.len() as f64,
            subtitle_y,
            subtitle_size,
            subtitle_height: subtitle_line * subtitle_lines.len() as f64,
            ..Default::default()
        };
        let bottom = if !draw {
            // The working cube is already open below this card.
            layout.card_y + card_height
        } else if vertical {
            let button = (width * 0.38).clamp(116., 184.).min(stage * 0.22).round();
            let arrow = (stage * 0.28).clamp(140., 240.).round();
            let space = ((stage - card_height - button - arrow) / 5.)
                .clamp(10., 42.)
                .round();
            let height = card_height + space * 2. + arrow + button;
            layout.card_y = ((stage - height) / 2.).round().max(12.);
            layout.button_x = width / 2.;
            layout.button_y = layout.card_y + height - button / 2.;
            layout.button_size = button;
            layout.arrow_x = width / 2.;
            layout.arrow_y = layout.card_y + card_height + space + arrow / 2.;
            layout.arrow_length = arrow;
            layout.card_y + height
        } else {
            let button = (row * 0.18).min(stage * 0.58).round();
            let y = (stage / 2.).max(card_height / 2. + 12.);
            let space = row - card_width - button;
            let arrow = (space * 0.87).min(stage).round();
            layout.card_x = (width - row) / 2.;
            layout.card_y = y - card_height / 2.;
            layout.button_x = width - layout.card_x - button / 2.;
            layout.button_y = y;
            layout.button_size = button;
            layout.arrow_x = layout.card_x + card_width + space / 2.;
            layout.arrow_y = y;
            layout.arrow_length = arrow;
            y + 0.5 * card_height.max(button).max(arrow * 0.8)
        };

        let outlines = |font: &Paragraph, lines: &[&[Word]], size, leading| {
            let mut ink = Vec::new();
            if draw {
                let mut baseline = font.ascent * size;
                for words in lines {
                    font.center_line(words, size, column, baseline, &mut ink);
                    baseline += leading;
                }
            }
            ink
        };
        Self {
            layout,
            bottom,
            title_ink: outlines(heading, &title_lines, title_size, title_line),
            subtitle_ink: outlines(subhead, &subtitle_lines, subtitle_size, subtitle_line),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marquee_fits_between_card_and_cap_on_the_fold_axis() {
        for (width, height, vertical) in [
            (1800., 988., false),
            (1280., 718., false),
            (720., 320., false),
            (768., 942., true),
            (390., 762., true),
            (320., 640., true),
        ] {
            let print = Print::layout(width, height, vertical, true);
            assert!(!print.title_ink.is_empty() && !print.subtitle_ink.is_empty());
            let p = print.layout;
            assert_eq!(
                PRINT[0].wrap(p.column / p.title_size).last().unwrap().len(),
                2
            );
            assert!(p.title_y > 0. && p.title_y + p.title_height <= p.subtitle_y);
            assert!(p.subtitle_y + p.subtitle_height < p.card_height);
            assert!(p.card_x >= 0. && p.card_y >= 0. && print.bottom < height);
            let radius = p.button_size / 2.;
            let half = p.arrow_length / 2.;
            if vertical {
                assert_eq!(p.button_x, width / 2.);
                assert_eq!(p.arrow_x, p.button_x);
                assert!(p.card_y + p.card_height < p.arrow_y - half);
                assert!(p.arrow_y + half < p.button_y - radius);
                assert!((height - print.bottom - p.card_y).abs() <= 1.);
            } else {
                assert_eq!(p.button_y, height / 2.);
                assert_eq!(p.arrow_y, p.button_y);
                assert!(p.card_x + p.card_width < p.arrow_x - half);
                assert!(p.arrow_x + half < p.button_x - radius);
                assert!((width - p.button_x - radius - p.card_x).abs() < 1.);
            }
        }
    }
}
