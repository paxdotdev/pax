//! Component-owned input defaults and their original source coordinates.
use crate::{GradientElement, GradientShapeDefinition, SettingElement, ValueDefinition};
use pax_message::serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range};

/// A component-owned literal or formula, applied per instance below caller settings.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(crate = "pax_message::serde")]
pub struct PropertyDefault {
    pub name: String,
    pub value: ValueDefinition,
}

/// Byte ranges in the unformatted UTF-8 source. A source fingerprint guards Rust
/// spans because cfg expansion can select differently named paths to the same type.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(crate = "pax_message::serde")]
pub struct DefaultSource {
    pub path: String,
    pub owner: DefaultOwner,
    pub fields: BTreeMap<String, FieldSource>,
    /// Template spellings resolved in the declaring Rust module, including re-exports.
    #[serde(default)]
    pub tags: BTreeMap<String, crate::TypeId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(crate = "pax_message::serde")]
pub enum DefaultOwner {
    Template,
    Inline { version: String, body: Range<usize> },
    Fields { version: String },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(crate = "pax_message::serde")]
pub struct FieldSource {
    pub insert: usize,
    pub declaration: Option<DeclarationRange>,
    #[serde(default)]
    pub conditional_declaration: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(crate = "pax_message::serde")]
pub struct DeclarationRange {
    pub entry: Range<usize>,
    pub value: Range<usize>,
}

impl PropertyDefault {
    /// Public input names referenced by this validated declaration.
    pub fn siblings(&self) -> Vec<&str> {
        let mut names = Vec::new();
        dependencies(&self.value, &mut names).expect("validated component default");
        names
    }
}


fn dependencies<'a>(value: &'a ValueDefinition, names: &mut Vec<&'a str>) -> Result<(), String> {
    match value {
        ValueDefinition::LiteralValue(_) => (),
        ValueDefinition::Expression(info) => {
            names.extend(info.dependencies.iter().map(String::as_str))
        }
        ValueDefinition::Identifier(i) => names.push(&i.name),
        ValueDefinition::List(list) => {
            for value in list {
                dependencies(value, names)?;
            }
        }
        ValueDefinition::Block(block) => {
            for e in &block.elements {
                if let SettingElement::Setting(_, v) = e {
                    dependencies(v, names)?;
                }
            }
        }
        ValueDefinition::Gradient(g) => {
            match &g.shape {
                GradientShapeDefinition::Linear { start, end } => {
                    for v in [start, end].into_iter().flatten() {
                        dependencies(v, names)?;
                    }
                }
                GradientShapeDefinition::Radial { start, end, radius } => {
                    for v in [start, end, radius] {
                        dependencies(v, names)?;
                    }
                }
                GradientShapeDefinition::Mesh { rows } => dependencies(rows, names)?,
            }
            for e in &g.elements {
                if let GradientElement::Stop(stop) = e {
                    dependencies(&stop.color, names)?;
                }
            }
        }
        _ => return Err("expected a Pax literal or PAXEL formula".into()),
    }
    Ok(())
}

#[cfg(feature = "parsing")]
pub mod parsing {
    use super::*;
    use crate::{parsing::parse_value_definition, PropertyDefinition};
    use pax_language::interpreter::{PaxExpression, PaxPrimary};
    use pax_language::{parse_pax_str, Pair, Rule};
    use pax_runtime_api::PaxValue;
    use std::{
        collections::BTreeSet,
        panic::{catch_unwind, AssertUnwindSafe},
    };

    /// Check the field annotation before either Rust expansion or source lowering.
    pub fn field_annotation(
        field: &syn::Field,
        eligible: bool,
        primitive_or_svg: bool,
    ) -> Result<Option<&syn::Attribute>, syn::Error> {
        let mut attributes = field
            .attrs
            .iter()
            .filter(|a| a.path.is_ident("pax_default"));
        let Some(attr) = attributes.next() else {
            return Ok(None);
        };
        if !eligible || !primitive_or_svg {
            return Err(syn::Error::new_spanned(attr,"#[pax_default] requires a public property on a primitive or SVG component; use @defaults in a Pax template"));
        }
        if let Some(duplicate) = attributes.next() {
            return Err(syn::Error::new_spanned(
                duplicate,
                "duplicate #[pax_default] on the same field",
            ));
        }
        Ok(Some(attr))
    }

    #[derive(Default)]
    pub struct DefaultBlock {
        pub entries: BTreeMap<String, DeclarationRange>,
        pub insert: Option<usize>,
    }

    pub fn source_block(ast: Pair<Rule>) -> Result<DefaultBlock, String> {
        let mut result = DefaultBlock::default();
        for block in ast
            .into_inner()
            .filter(|p| p.as_rule() == Rule::defaults_block_declaration)
        {
            if result.insert.replace(block.as_span().end() - 1).is_some() {
                return Err(format!("duplicate @defaults at {:?}", block.line_col()));
            }
            for entry in block
                .into_inner()
                .filter(|p| p.as_rule() == Rule::settings_key_value_pair)
            {
                let mut parts = entry.clone().into_inner();
                let key = parts.next().unwrap().into_inner().next().unwrap();
                let rhs = parts.next().unwrap();
                // An optional unit or comma can consume following indentation in Pest.
                // A source edit owns the declaration's tokens, including quoted whitespace.
                let range = |p: &Pair<Rule>| {
                    let raw = p.as_str();
                    let start = p.as_span().start() + raw.len() - raw.trim_start().len();
                    start..start + raw.trim().len()
                };
                if result
                    .entries
                    .insert(
                        key.as_str().into(),
                        DeclarationRange {
                            entry: range(&entry),
                            value: range(&rhs),
                        },
                    )
                    .is_some()
                {
                    return Err(format!(
                        "duplicate default for {} at {:?}",
                        key.as_str(),
                        key.line_col()
                    ));
                }
            }
        }
        Ok(result)
    }

    fn parse_rhs(raw: &str) -> Result<ValueDefinition, String> {
        let value = parse_pax_str(Rule::default_value_input, raw)?
            .into_inner()
            .next()
            .unwrap()
            .into_inner()
            .find(|p| p.as_rule() != Rule::comment)
            .ok_or("missing default value")?;
        catch_unwind(AssertUnwindSafe(|| parse_value_definition(value))).map_err(|panic| {
            panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or("invalid default value".into())
        })
    }

    fn numeric_type(ty: &str) -> bool {
        matches!(
            ty,
            "u8" | "u16"
                | "u32"
                | "u64"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "isize"
                | "f32"
                | "f64"
        )
    }

    // Only check conversions whose input kind is known without executing user
    // helpers or reading an instance. PAXEL performs value-dependent checks.
    fn known_input(ty: &str) -> Option<PaxValue> {
        Some(match ty {
            "bool" => PaxValue::Bool(false),
            "String" | "std::string::String" => PaxValue::String(String::new()),
            "pax_engine::api::Size" => PaxValue::Size(Default::default()),
            "pax_engine::api::Color" => PaxValue::Color(Default::default()),
            "pax_engine::api::Rotation" => PaxValue::Rotation(Default::default()),
            _ if numeric_type(ty) => PaxValue::Numeric(0.into()),
            _ => return None,
        })
    }

    fn expression_input(expr: &PaxExpression, fields: &[PropertyDefinition]) -> Option<PaxValue> {
        match expr {
            PaxExpression::Primary(p) => match &**p {
                PaxPrimary::Literal(v) => Some(v.clone()),
                PaxPrimary::Identifier(id, accessors) if accessors.is_empty() => {
                    let field = fields.iter().find(|f| f.name == id.name)?;
                    known_input(&field.type_id.to_string())
                }
                PaxPrimary::Grouped(inner, None) => expression_input(inner, fields),
                PaxPrimary::List(_) | PaxPrimary::Tuple(_) => Some(PaxValue::Vec(vec![])),
                PaxPrimary::Object(_) => Some(PaxValue::Object(vec![])),
                _ => None,
            },
            PaxExpression::Infix(i)
                if matches!(
                    i.operator_name(),
                    "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||"
                ) =>
            {
                Some(PaxValue::Bool(false))
            }
            PaxExpression::Infix(i)
                if matches!(i.operator_name(), "+" | "-" | "*" | "/" | "%")
                    && matches!(
                        expression_input(i.lhs(), fields),
                        Some(PaxValue::Numeric(_))
                    )
                    && matches!(
                        expression_input(i.rhs(), fields),
                        Some(PaxValue::Numeric(_))
                    ) =>
            {
                Some(PaxValue::Numeric(0.into()))
            }
            PaxExpression::Prefix(p) if p.operator_name() == "!" => Some(PaxValue::Bool(false)),
            _ => None,
        }
    }

    fn check_type(
        field: &PropertyDefinition,
        value: &ValueDefinition,
        fields: &[PropertyDefinition],
    ) -> Result<(), String> {
        use pax_runtime_api::{CoercionRules, Color, Rotation, Size};
        let ty = field.type_id.to_string();
        let check = |v: PaxValue| {
            let error = match ty.as_str() {
                "bool" => bool::try_coerce(v).err(),
                "String" | "std::string::String" => String::try_coerce(v).err(),
                "pax_engine::api::Size" => Size::try_coerce(v).err(),
                "pax_engine::api::Rotation" => Rotation::try_coerce(v).err(),
                "pax_engine::api::Color" => Color::try_coerce(v).err(),
                ty if numeric_type(ty) => f64::try_coerce(v).err(),
                _ => None,
            };
            error.map_or(Ok(()), |e| Err(format!("expected {ty}: {e}")))
        };
        fn check_expr(
            expr: &PaxExpression,
            fields: &[PropertyDefinition],
            check: &impl Fn(PaxValue) -> Result<(), String>,
        ) -> Result<(), String> {
            if let PaxExpression::Ternary(t) = expr {
                check_expr(t.then_branch(), fields, check)?;
                check_expr(t.else_branch(), fields, check)
            } else {
                expression_input(expr, fields).map_or(Ok(()), check)
            }
        }
        match value {
            ValueDefinition::LiteralValue(v) => check(v.clone()),
            ValueDefinition::List(_) => check(PaxValue::Vec(vec![])),
            ValueDefinition::Block(_) | ValueDefinition::Gradient(_)
                if numeric_type(&ty) || ty == "bool" || ty == "String" => Err(format!("expected {ty}, found a structured value")),
            ValueDefinition::Expression(info) => check_expr(&info.expression, fields, &check),
            ValueDefinition::Identifier(id) => fields
                .iter()
                .find(|f| f.name == id.name)
                .and_then(|f| known_input(&f.type_id.to_string()))
                .map_or(Ok(()), check),
            _ => Ok(()),
        }
    }

    /// Validate every declaration (even masked ones) before publishing the new
    /// program. The returned order also determines when final sibling handles
    /// can safely be captured by an instance.
    pub fn lower(
        source: &str,
        entries: &BTreeMap<String, DeclarationRange>,
        fields: &BTreeMap<String, FieldSource>,
        types: &[PropertyDefinition],
    ) -> Result<Vec<PropertyDefault>, String> {
        let mut pending = BTreeMap::new();
        for (name, span) in entries {
            let at = |err: String| format!("default {name} at byte {}: {err}", span.value.start);
            let field = types
                .iter()
                .find(|f| f.name == *name && fields.contains_key(name))
                .ok_or_else(|| at("expected a declared public property".into()))?;
            let value = parse_rhs(
                source
                    .get(span.value.clone())
                    .ok_or("source range has moved")?,
            )
            .map_err(at)?;
            catch_unwind(AssertUnwindSafe(|| check_type(field, &value, types)))
                .map_err(|_| at(format!("invalid value for {}", field.type_id)))?
                .map_err(at)?;
            let mut deps = Vec::new();
            dependencies(&value, &mut deps).map_err(at)?;
            for dep in &deps {
                if !fields.contains_key(*dep) {
                    return Err(at(format!("unknown sibling property {dep}")));
                }
            }
            let edges: Vec<_> = deps
                .into_iter()
                .filter(|d| entries.contains_key(*d))
                .map(str::to_owned)
                .collect();
            pending.insert(name.clone(), (edges, value));
        }
        fn visit(
            name: &str,
            pending: &BTreeMap<String, (Vec<String>, ValueDefinition)>,
            done: &mut BTreeSet<String>,
            path: &mut Vec<String>,
            result: &mut Vec<PropertyDefault>,
        ) -> Result<(), Vec<String>> {
            if done.contains(name) {
                return Ok(());
            }
            if let Some(i) = path.iter().position(|p| p == name) {
                let mut cycle = path[i..].to_vec();
                cycle.push(name.into());
                return Err(cycle);
            }
            path.push(name.into());
            let (edges, value) = &pending[name];
            for dep in edges {
                visit(dep, pending, done, path, result)?;
            }
            path.pop();
            done.insert(name.into());
            result.push(PropertyDefault {
                name: name.into(),
                value: value.clone(),
            });
            Ok(())
        }
        let mut result = Vec::new();
        let mut done = BTreeSet::new();
        for name in pending.keys() {
            if let Err(cycle) = visit(name, &pending, &mut done, &mut Vec::new(), &mut result) {
                let locations = cycle[..cycle.len() - 1]
                    .iter()
                    .map(|field| format!("{field} at byte {}", entries[field].value.start))
                    .collect::<Vec<_>>();
                return Err(format!(
                    "default cycle: {} ({})",
                    cycle.join(" → "),
                    locations.join(", ")
                ));
            }
        }
        Ok(result)
    }
}
