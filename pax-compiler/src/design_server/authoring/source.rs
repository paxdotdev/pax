use pax_language::{parse_pax_str, Pair, Rule};
use pax_manifest::LocationInfo;
use std::ops::Range;

/// Ranges are UTF-8 byte offsets in the exact source snapshot checked at commit.
pub(super) struct Edit {
    pub range: Range<usize>,
    pub replacement: String,
}
pub(super) struct Tag<'a> {
    whole: Pair<'a, Rule>,
    opening: Pair<'a, Rule>,
}

pub(super) fn tag<'a>(
    source: &'a str,
    location: &LocationInfo,
    matches_name: impl Fn(&str) -> bool,
) -> Result<Tag<'a>, String> {
    let ast = parse_pax_str(Rule::pax_component_definition, source)?;
    for whole in ast.into_inner().flatten() {
        let opening = match whole.as_rule() {
            Rule::matched_tag => whole
                .clone()
                .into_inner()
                .next()
                .ok_or("Missing opening tag")?,
            Rule::self_closing_tag => whole.clone(),
            _ => continue,
        };
        let (line, column) = opening.line_col();
        if (line - 1, column - 1) == location.start_line_col
            && opening
                .clone()
                .into_inner()
                .next()
                .is_some_and(|p| matches_name(p.as_str()))
        {
            return Ok(Tag { whole, opening });
        }
    }
    Err("The selected tag has moved. Select it again on the updated stage.".into())
}
impl<'a> Tag<'a> {
    fn attributes(&self) -> impl Iterator<Item = (&'a str, &'a str, Range<usize>, Range<usize>)> {
        self.opening
            .clone()
            .into_inner()
            .filter(|pair| pair.as_rule() == Rule::attribute_key_value_pair)
            .filter_map(|attr| {
                let raw = attr.as_str();
                let (name, value) = raw.split_once('=')?;
                let start = attr.as_span().start();
                let rhs_start = start + raw.len() - value.trim_start().len();
                let rhs = value.trim();
                let end = rhs_start + rhs.len();
                Some((name.trim(), rhs, start..end, rhs_start..end))
            })
    }

    pub fn settings(&self) -> std::collections::BTreeMap<String, String> {
        self.attributes()
            .map(|(key, value, _, _)| (key.to_owned(), value.to_owned()))
            .collect()
    }

    fn ranges(&self, name: &str) -> Result<Option<(Range<usize>, Range<usize>)>, String> {
        let mut matches = self.attributes().filter(|(key, ..)| *key == name);
        let first = matches.next().map(|(_, _, whole, rhs)| (whole, rhs));
        if matches.next().is_some() {
            return Err(
                "This setting is present more than once. Resolve it in source first.".into(),
            );
        }
        Ok(first)
    }

    pub fn remove(&self, name: &str, source: &str) -> Result<Edit, String> {
        let mut range = self.ranges(name)?.map(|(whole, _)| whole).unwrap_or(0..0);
        if range.start > 0 && source.as_bytes()[range.start - 1] == b' ' {
            range.start -= 1;
        }
        Ok(Edit {
            range,
            replacement: String::new(),
        })
    }

    pub fn setting(&self, name: &str, value: String) -> Result<Edit, String> {
        if let Some((_, range)) = self.ranges(name)? {
            return Ok(Edit {
                range,
                replacement: value,
            });
        }
        let close = self.opening.as_span().end()
            - if self.opening.as_rule() == Rule::self_closing_tag {
                2
            } else {
                1
            };
        Ok(Edit {
            range: close..close,
            replacement: format!(" {name}={value}"),
        })
    }

    pub fn wrap(&self, source: &str, effect: &str) -> Edit {
        let span = self.whole.as_span();
        let line = source[..span.start()].rsplit('\n').next().unwrap_or("");
        let indent: String = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        Edit {
            range: span.start()..span.end(),
            replacement: format!(
                "<{effect} width=100% height=100%>\n{indent}    {}\n{indent}</{effect}>",
                span.as_str()
            ),
        }
    }
}

pub(super) fn fingerprint(source: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(source.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn replace(source: &str, edit: Edit) -> String {
        let mut text = source.to_owned();
        text.replace_range(edit.range, &edit.replacement);
        text
    }
    #[test]
    fn changes_only_the_selected_utf8_value_and_wraps_the_complete_element() {
        let text = "<Text>Été</Text>\n  <Water\n    amplitude = { self.outer_amp } density=1.2><Button>Go</Button></Water>\n<Water density=1.8/>";
        let location = LocationInfo {
            start_line_col: (1, 2),
            end_line_col: (2, 47),
        };
        let target = tag(text, &location, |name| name == "Water").unwrap();
        assert_eq!(
            replace(text, target.setting("density", "2.5".into()).unwrap()),
            text.replacen("1.2", "2.5", 1)
        );
        assert_eq!(
            replace(
                text,
                target.setting("amplitude", "{outer_amp}".into()).unwrap()
            ),
            text.replace("{ self.outer_amp }", "{outer_amp}")
        );
        let wrapped = replace(text, target.wrap(text, "Blur"));
        assert!(wrapped.contains("</Button></Water>\n  </Blur>\n<Water density=1.8/>"));
        assert!(wrapped.starts_with("<Text>Été</Text>"));
    }

    #[test]
    fn inserts_one_missing_attribute_before_a_self_closing_delimiter() {
        let text = "<Water/>";
        let loc = LocationInfo {
            start_line_col: (0, 0),
            end_line_col: (0, 8),
        };
        assert_eq!(
            replace(
                text,
                tag(text, &loc, |name| name == "Water")
                    .unwrap()
                    .setting("density", "2".into())
                    .unwrap()
            ),
            "<Water density=2/>"
        );
    }
}
