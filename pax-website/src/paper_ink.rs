use super::Command;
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
    pub title_size: f64,
    pub title_width: f64,
    pub title_height: f64,
    pub subtitle_size: f64,
    pub subtitle_height: f64,
    pub top: f64,
    pub subtitle: f64,
    pub button_size: f64,
    pub button_y: f64,
    pub bottom: f64,
    pub title_ink: Vec<PathElement>,
    pub subtitle_ink: Vec<PathElement>,
}

impl Print {
    pub fn layout(width: f64, stage_height: f64, draw: bool) -> Self {
        let [heading, subhead] = &PRINT;
        let mobile = width < 900.;
        let margin = if mobile { 24. } else { (width * 0.06).round() };
        let column = (width - 2. * margin).max(1.);
        // Keep “interactive graphics” together, even on a short, wide screen.
        let title_size = (column / if width < 600. { 10. } else { 13. })
            .min(stage_height * 0.13)
            .clamp(24., 148.)
            .floor();
        let title_width = column.min(13. * title_size);
        let fit = ((column - 1.) / subhead.advance(subhead.words)).floor();
        let subtitle_size = if fit < 18. {
            22.
        } else {
            fit.min(stage_height * 0.056)
                .min(0.03 * width)
                .clamp(18., 42.)
                .round()
        };
        let title_lines = heading.wrap(title_width / title_size);
        let subtitle_lines = subhead.wrap(column / subtitle_size);
        let title_line = (heading.line * title_size).round();
        let subtitle_line = (subhead.line * subtitle_size).round();
        let title_bottom = title_line * (title_lines.len() - 1) as f64
            + heading.last_line_bottom(title_lines.last().unwrap(), title_size);
        let subtitle_bottom = subtitle_line * (subtitle_lines.len() - 1) as f64
            + subhead.last_line_bottom(subtitle_lines.last().unwrap(), subtitle_size);
        let subtitle_cap = (subhead.ascent - subhead.cap_height) * subtitle_size;
        let gap = (stage_height * 0.067).clamp(21., 48.).round();
        let button_size = if draw {
            (width * 0.27)
                .clamp(137., 212.)
                .min(stage_height * 0.32)
                .round()
        } else {
            0.
        };
        // Center the visible group from the first capitals to the bezel.
        let first_cap = (heading.ascent - heading.cap_height) * title_size;
        let subtitle_y = (title_bottom + gap - subtitle_cap).round();
        let button_top = (subtitle_y + subtitle_bottom + gap).round();
        let block = button_top + button_size;
        let top = if draw {
            ((stage_height - block - first_cap) / 2.).max(0.)
        } else {
            (stage_height * 0.13).clamp(76., 158.)
        }
        .round();
        let subtitle = top + subtitle_y;
        let button_y = top + button_top;
        // Local coordinates let each outline scale around the same center
        // as its selectable text without rebuilding glyphs during scrolling.
        let outlines = |font: &Paragraph, lines: &[&[Word]], size, width, leading| {
            let mut ink = Vec::new();
            if draw {
                let mut baseline = font.ascent * size;
                for words in lines {
                    font.center_line(words, size, width, baseline, &mut ink);
                    baseline += leading;
                }
            }
            ink
        };
        Self {
            title_size,
            title_width,
            title_height: title_line * title_lines.len() as f64,
            subtitle_size,
            subtitle_height: subtitle_line * subtitle_lines.len() as f64,
            top,
            subtitle,
            button_size,
            button_y,
            bottom: button_y + button_size,
            title_ink: outlines(heading, &title_lines, title_size, title_width, title_line),
            subtitle_ink: outlines(
                subhead,
                &subtitle_lines,
                subtitle_size,
                column,
                subtitle_line,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closed_panel_centers_the_copy_and_button() {
        for (width, height) in [(1440., 818.), (720., 320.), (390., 762.), (320., 640.)] {
            let print = Print::layout(width, height, true);
            assert!(!print.title_ink.is_empty() && !print.subtitle_ink.is_empty());
            let title = &PRINT[0];
            let lines = title.wrap(print.title_width / print.title_size);
            assert_eq!(lines.last().unwrap().len(), 2);
            let first_cap = print.top + (title.ascent - title.cap_height) * print.title_size;
            assert!((first_cap - (height - print.bottom)).abs() <= 1.);
            let subtitle = &PRINT[1];
            let column = width
                - if width < 900. {
                    48.
                } else {
                    2. * (width * 0.06).round()
                };
            let sublines = subtitle.wrap(column / print.subtitle_size);
            let bottom = |y: f64, font: &Paragraph, size: f64, lines: &[&[Word]]| {
                y + (lines.len() - 1) as f64 * (font.line * size).round()
                    + font.last_line_bottom(lines.last().unwrap(), size)
            };
            let above = print.subtitle
                + (subtitle.ascent - subtitle.cap_height) * print.subtitle_size
                - bottom(print.top, title, print.title_size, &lines);
            let below =
                print.button_y - bottom(print.subtitle, subtitle, print.subtitle_size, &sublines);
            assert!(above > 0. && (above - below).abs() <= 1.);
            assert!(print.bottom < height);
            assert!(print.button_size > 0. && print.bottom == print.button_y + print.button_size);
        }
    }
}
