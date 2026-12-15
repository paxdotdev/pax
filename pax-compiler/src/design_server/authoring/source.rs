use pax_language::{parse_pax_str, Pair, Rule};
use pax_manifest::{selectors::is_selector_identifier, LocationInfo};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

/// Ranges are UTF-8 byte offsets in the exact source snapshot checked at commit.
#[derive(Clone)]
pub(super) struct Edit {
    pub range: Range<usize>,
    pub replacement: String,
}
#[derive(Clone)]
pub(super) struct Patch {
    edits: Vec<Edit>,
    /// The start of the selected opening tag in the current snapshot.
    pub selection: Option<usize>,
}

impl Patch {
    pub fn single(edit: Edit) -> Self {
        Self {
            edits: vec![edit],
            selection: None,
        }
    }

    // Keep an inverse per range. Duplicating a subtree may also copy selector
    // blocks far away from it, and undo needn't retain the intervening source.
    pub fn apply(mut self, source: &str) -> Result<(String, Self), String> {
        self.edits.sort_by_key(|e| e.range.start);
        let mut next = String::with_capacity(source.len());
        let mut cursor = 0;
        let mut selection = self.selection;
        for edit in &mut self.edits {
            next.push_str(
                source
                    .get(cursor..edit.range.start)
                    .ok_or("Overlapping source edits.")?,
            );
            let start = next.len();
            next.push_str(&edit.replacement);
            cursor = edit.range.end;
            // An insertion exactly at the anchor selects the copy in front.
            if let Some(anchor) = self.selection.filter(|s| edit.range.start < *s) {
                let remaining = anchor
                    .checked_sub(cursor)
                    .ok_or("Edit crosses the selected tag.")?;
                selection = Some(next.len() + remaining);
            }
            edit.replacement = source[edit.range.clone()].to_owned();
            edit.range = start..next.len();
        }
        next.push_str(&source[cursor..]);
        self.selection = selection;
        Ok((next, self))
    }
}

pub(super) struct Tag<'a> {
    component: Pair<'a, Rule>,
    whole: Pair<'a, Rule>,
    opening: Pair<'a, Rule>,
}

pub(super) fn tag<'a>(
    source: &'a str,
    location: &LocationInfo,
    matches_name: impl Fn(&str) -> bool,
) -> Result<Tag<'a>, String> {
    let ast = parse_pax_str(Rule::pax_component_definition, source)?;
    tag_in(ast, location, matches_name)
}

fn tag_in<'a>(
    ast: Pair<'a, Rule>,
    location: &LocationInfo,
    matches_name: impl Fn(&str) -> bool,
) -> Result<Tag<'a>, String> {
    for whole in ast.clone().into_inner().flatten() {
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
            return Ok(Tag {
                component: ast,
                whole,
                opening,
            });
        }
    }
    Err("The selected tag has moved. Select it again on the updated stage.".into())
}

fn attribute(attr: Pair<'_, Rule>) -> Option<(&str, &str, Range<usize>, Range<usize>)> {
    if attr.as_rule() != Rule::attribute_key_value_pair {
        return None;
    }
    let raw = attr.as_str();
    let (name, value) = raw.split_once('=')?;
    let start = attr.as_span().start();
    let rhs_start = start + raw.len() - value.trim_start().len();
    let rhs = value.trim();
    let end = rhs_start + rhs.len();
    Some((name.trim(), rhs, start..end, rhs_start..end))
}

impl<'a> Tag<'a> {
    fn attributes(&self) -> impl Iterator<Item = (&'a str, &'a str, Range<usize>, Range<usize>)> {
        self.opening.clone().into_inner().filter_map(attribute)
    }

    pub fn settings(&self) -> BTreeMap<String, String> {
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
        let last = self
            .opening
            .clone()
            .into_inner()
            .last()
            .ok_or("Missing tag name")?;
        let close = last.as_span().start() + last.as_str().trim_end().len();
        Ok(Edit {
            range: close..close,
            replacement: format!(" {name}={value}"),
        })
    }

    pub fn transform(&self, edits: Vec<Edit>, duplicate: bool) -> Result<Patch, String> {
        let selection = Some(self.whole.as_span().start());
        let edits = if duplicate {
            self.duplicate(edits)?
        } else {
            edits
        };
        Ok(Patch { edits, selection })
    }

    fn duplicate(&self, mut edits: Vec<Edit>) -> Result<Vec<Edit>, String> {
        let span = self.whole.as_span();
        let mut taken = HashSet::new();
        let mut ids = Vec::new();
        let mut selectors = Vec::new();
        // Reserve even currently unmatched #selectors so a new ID cannot
        // accidentally acquire a style or timeline.
        for pair in self.component.clone().into_inner().flatten() {
            match pair.as_rule() {
                Rule::attribute_key_value_pair => {
                    let Some(("id", raw, _, range)) = attribute(pair) else {
                        continue;
                    };
                    let id = raw
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .unwrap_or(raw);
                    taken.insert(id.to_owned());
                    if (span.start()..span.end()).contains(&range.start) {
                        if raw == id && !is_selector_identifier(id) {
                            return Err(
                                "A copy needs static IDs on the element and its children.".into()
                            );
                        }
                        ids.push((id, raw != id, range));
                    }
                }
                Rule::selector_block | Rule::timeline_selector_block => {
                    let Some(selector) = pair
                        .clone()
                        .into_inner()
                        .flatten()
                        .find(|p| p.as_rule() == Rule::selector && p.as_str().starts_with('#'))
                    else {
                        continue;
                    };
                    let id = selector.into_inner().next().ok_or("Missing selector ID")?;
                    taken.insert(id.as_str().to_owned());
                    selectors.push((id, pair));
                }
                _ => {}
            }
        }

        let mut renamed = BTreeMap::new();
        for (id, quoted, range) in ids {
            let mut fresh = format!("{id}_copy");
            let mut suffix = 2;
            while !taken.insert(fresh.clone()) {
                fresh = format!("{id}_copy{suffix}");
                suffix += 1;
            }
            if renamed.insert(id, fresh.clone()).is_some() {
                return Err(format!(
                    "The selected subtree contains more than one id={id}."
                ));
            }
            edits.push(Edit {
                range,
                replacement: if quoted {
                    format!("\"{fresh}\"")
                } else {
                    fresh
                },
            });
        }

        for edit in &mut edits {
            edit.range.start -= span.start();
            edit.range.end -= span.start();
        }
        let (copy, _) = Patch {
            edits,
            selection: None,
        }
        .apply(span.as_str())?;
        let source = self.component.as_str();
        let newline = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let insert = |at: usize, mut text: String| {
            let prefix = source[..at].rsplit('\n').next().unwrap_or("");
            if prefix.trim().is_empty() {
                text.push_str(newline);
                text.push_str(prefix);
            } else {
                text.push(' ');
            }
            Edit {
                range: at..at,
                replacement: text,
            }
        };
        let mut copies = vec![insert(span.start(), copy)];
        for (id, block) in selectors {
            if let Some(fresh) = renamed.get(id.as_str()) {
                let at = block.as_span().start();
                let mut rule = block.as_str().trim_end().to_owned();
                rule.replace_range(id.as_span().start() - at..id.as_span().end() - at, fresh);
                copies.push(insert(at, rule));
            }
        }
        Ok(copies)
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

    /// Preserve both complete subtrees, including body whitespace and bindings.
    /// The content and coverage roles determine their order inside the Mask.
    pub fn mask(
        &self,
        location: &LocationInfo,
        matches_name: impl Fn(&str) -> bool,
    ) -> Result<Patch, String> {
        let source = self.component.as_str();
        let content = self.whole.as_span();
        let mask = tag_in(self.component.clone(), location, matches_name)?
            .whole
            .as_span();
        let (first, last) = if content.start() < mask.start() {
            (content, mask)
        } else {
            (mask, content)
        };
        let gap = source
            .get(first.end()..last.start())
            .filter(|text| text.trim().is_empty())
            .ok_or("Mask needs adjacent siblings without intervening tags or comments.")?;
        let start = first.start();
        let (content, mask) = (content.as_str(), mask.as_str());
        let replacement = if gap.contains('\n') {
            let newline = if gap.contains("\r\n") { "\r\n" } else { "\n" };
            let line = source[..start].rsplit('\n').next().unwrap_or("");
            let indent = &line[..line.len() - line.trim_start().len()];
            format!("<Mask width=100% height=100%>{newline}{indent}    {content}{gap}    {mask}{newline}{indent}</Mask>")
        } else {
            format!("<Mask width=100% height=100%>{content}{gap}{mask}</Mask>")
        };
        Ok(Patch {
            edits: vec![Edit {
                range: start..last.end(),
                replacement,
            }],
            selection: Some(start),
        })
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

    #[test]
    fn copying_inline_keeps_siblings_and_their_rules_on_one_line() {
        let text = "<Group><!-- Été --><Group id=tag/></Group>\n@settings { #tag { x: 8px } }";
        let loc = LocationInfo {
            start_line_col: (0, "<Group><!-- Été -->".chars().count()),
            end_line_col: (0, 0),
        };
        let patch = tag(text, &loc, |name| name == "Group")
            .unwrap()
            .transform(vec![], true)
            .unwrap();
        let (next, undo) = patch.apply(text).unwrap();
        assert_eq!(next, "<Group><!-- Été --><Group id=tag_copy/> <Group id=tag/></Group>\n@settings { #tag_copy { x: 8px } #tag { x: 8px } }");
        assert_eq!(undo.apply(&next).unwrap().0, text);
    }
}
