//! Compile PAXEL inside a Rust macro using the template parser and AST emitter.

use pax_language::{interpreter::parse_pax_expression_from_pair, parse_pax_err, Pair, Rule};
use pax_manifest::ExpressionInfo;
use proc_macro2::{Delimiter, Ident, Spacing, Span, TokenStream, TokenTree};
use quote::quote;
use std::collections::{HashMap, HashSet};
use syn::{Error, Result};

mod emit;
use emit::to_rust_paxel;

/// Entry point for the engine's `paxel!` macro.
pub fn expand(input: TokenStream) -> Result<TokenStream> {
    let mut source = Source::default();
    source.append(input);
    let body = parse_pax_err(Rule::expression_body, &source.text)
        .map_err(|error| Error::new(Span::call_site(), format!("invalid PAXEL: {error}")))?;
    // The template grammar allows a following comma, tag or setting. Here
    // the entire macro input must be one expression.
    let rest = &source.text[body.as_span().end()..];
    if !rest.trim().is_empty() {
        return Err(Error::new(
            Span::call_site(),
            format!("unexpected input after PAXEL expression: {rest}"),
        ));
    }

    // The AST normalizes `self.field` to `field`. Record Rust paths first,
    // retaining the original identifier spans for diagnostics and hygiene.
    let captures = source.captures(body.clone())?;
    let info = ExpressionInfo::new(
        parse_pax_expression_from_pair(body)
            .map_err(|error| Error::new(Span::call_site(), error))?,
    );
    let expression: TokenStream = to_rust_paxel(&info.expression, "__paxel_engine")
        .parse()
        .map_err(|_| Error::new(Span::call_site(), "could not emit PAXEL expression"))?;
    let mut inputs = Vec::new();
    // An input may occur on both sides of an operator or in several branches.
    // Bind it once, in first-use order, without changing manifest serialization.
    let mut seen = HashSet::new();
    for key in &info.dependencies {
        if !seen.insert(key) {
            continue;
        }
        let (_, path) = captures
            .get(key.as_str())
            .ok_or_else(|| Error::new(Span::call_site(), format!("unbound PAXEL input `{key}`")))?;
        inputs.push(quote! {
            (#key, __paxel_engine::api::Variable::new_from_typed_property((#path).local()))
        });
    }
    let name = source.text;
    Ok(quote! {
        __paxel_engine::pax_runtime::bind_paxel(#name, {
            // The manifest emitter normally runs in a generated module. Keep
            // its constructors independent of types in the author's scope.
            #[allow(unused_imports)]
            use ::std::{boxed::Box, option::Option::{Some, None}, vec};
            #expression
        }, [#(#inputs),*])
    })
}

#[derive(Default)]
struct Source {
    text: String,
    names: HashMap<usize, Ident>,
}

impl Source {
    // TokenStream::to_string can insert spaces inside PAXEL units like
    // `50%` and `(value)px`. Preserve adjoining operators and delimiters,
    // but separate words and subtraction (Pax identifiers allow hyphens).
    fn append(&mut self, tokens: TokenStream) {
        let mut word = false;
        let mut separate_punct = false;
        for token in tokens {
            let next_word = matches!(token, TokenTree::Ident(_) | TokenTree::Literal(_));
            if word && (next_word || matches!(&token, TokenTree::Punct(p) if p.as_char() == '-'))
                || separate_punct && matches!(&token, TokenTree::Punct(_))
            {
                self.text.push(' ');
            }
            word = next_word;
            separate_punct = matches!(&token, TokenTree::Punct(p) if p.spacing() == Spacing::Alone);
            match token {
                TokenTree::Ident(ident) => {
                    let spelling = ident.to_string();
                    self.names.insert(self.text.len(), ident);
                    self.text.push_str(spelling.trim_start_matches("r#"));
                }
                TokenTree::Literal(value) => self.text.push_str(&value.to_string()),
                TokenTree::Punct(punct) => self.text.push(punct.as_char()),
                TokenTree::Group(group) => {
                    let (open, close) = match group.delimiter() {
                        Delimiter::Parenthesis | Delimiter::None => ('(', ')'),
                        Delimiter::Brace => ('{', '}'),
                        Delimiter::Bracket => ('[', ']'),
                    };
                    self.text.push(open);
                    self.append(group.stream());
                    self.text.push(close);
                }
            }
        }
    }

    fn ident(&self, pair: &Pair<'_, Rule>) -> Result<&Ident> {
        self.names
            .get(&pair.as_span().start())
            .ok_or_else(|| Error::new(Span::call_site(), "expected a Rust property name"))
    }

    fn captures<'a>(&self, body: Pair<'a, Rule>) -> Result<HashMap<&'a str, (bool, TokenStream)>> {
        let mut paths = HashMap::new();
        for symbol in body.into_inner().flatten().filter(|p| {
            matches!(
                p.as_rule(),
                Rule::xo_symbol | Rule::literal_list_access | Rule::literal_tuple_access
            )
        }) {
            if symbol.as_str().starts_with('@') {
                return Err(Error::new(
                    Span::call_site(),
                    "template globals are unavailable in paxel!; bind a local property instead",
                ));
            }
            let mut names = symbol
                .into_inner()
                .filter(|p| p.as_rule() == Rule::identifier);
            let first = names
                .next()
                .ok_or_else(|| Error::new(Span::call_site(), "expected a property name"))?;
            let member = matches!(first.as_str(), "self" | "this");
            let field = if member {
                names.next().ok_or_else(|| {
                    Error::new(Span::call_site(), "expected a property after `self.`")
                })?
            } else {
                first.clone()
            };
            let ident = self.ident(&field)?;
            let key = field.as_str();
            let path = if member {
                let receiver = Ident::new("self", self.ident(&first)?.span());
                quote!(#receiver.#ident)
            } else {
                quote!(#ident)
            };
            if let Some((was_member, _)) = paths.insert(key, (member, path)) {
                if was_member != member {
                    return Err(Error::new(
                        ident.span(),
                        format!("ambiguous PAXEL input: rename local `{key}` to distinguish it from `self.{key}`"),
                    ));
                }
            }
        }
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_operands_capture_one_handle_per_input() {
        let expression = expand(quote! {
            self.value > limit ? self.value - limit : limit
        })
        .unwrap();
        assert_eq!(
            expression
                .to_string()
                .matches("new_from_typed_property")
                .count(),
            2
        );
    }

    #[test]
    fn rejects_partial_unbound_and_ambiguous_inputs() {
        for (source, message) in [
            ("", "invalid PAXEL"),
            ("a +", "unexpected input"),
            ("left right", "unexpected input"),
            ("value, 42", "unexpected input"),
            ("value > = 42", "unexpected input"),
            ("pair.-1", "invalid tuple index"),
            ("9223372036854775808", "invalid integer"),
            ("Some(rgb(300,0,0))", "expected a color channel"),
            ("self", "expected a property"),
            ("@viewport.height", "template globals"),
            ("self.on && on", "ambiguous PAXEL input"),
        ] {
            let result = expand(source.parse().unwrap());
            let error = result.unwrap_err().to_string();
            assert!(error.contains(message), "{source}: {error}");
        }
    }
}
