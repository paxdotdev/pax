use pax_language::interpreter::{PaxAccessor, PaxExpression, PaxPrimary, PaxUnit};
use pax_runtime_api::{
    Color, ColorChannel, Duration, Numeric, PathElement, PaxValue, Percent, Rotation, Size,
};
use std::fmt::Write;

// Only Rust-side paxel! bindings need to construct an expression as Rust.
pub(super) fn to_rust_paxel(expression: &PaxExpression, engine_import_path: &str) -> String {
    Writer {
        api_path: format!("{engine_import_path}::api"),
        lang_path: format!("{engine_import_path}::pax_language::interpreter"),
    }
    .pax_expression(expression)
}

struct Writer {
    api_path: String,
    lang_path: String,
}

impl Writer {
    fn pax_expression(&self, expression: &PaxExpression) -> String {
        match expression {
            PaxExpression::Primary(primary) => format!(
                "{lp}::PaxExpression::Primary(Box::new({primary}))",
                lp = self.lang_path,
                primary = self.pax_primary(primary),
            ),
            PaxExpression::Prefix(prefix) => format!(
                "{lp}::PaxExpression::prefix({operator}, {rhs})",
                lp = self.lang_path,
                operator = rust_str(prefix.operator_name()),
                rhs = self.pax_expression(prefix.rhs()),
            ),
            PaxExpression::Infix(infix) => format!(
                "{lp}::PaxExpression::infix({lhs}, {operator}, {rhs})",
                lp = self.lang_path,
                lhs = self.pax_expression(infix.lhs()),
                operator = rust_str(infix.operator_name()),
                rhs = self.pax_expression(infix.rhs()),
            ),
            PaxExpression::Postfix(postfix) => format!(
                "{lp}::PaxExpression::postfix({lhs}, {operator})",
                lp = self.lang_path,
                lhs = self.pax_expression(postfix.lhs()),
                operator = rust_str(postfix.operator_name()),
            ),
            PaxExpression::Ternary(ternary) => format!(
                "{lp}::PaxExpression::ternary({condition}, {then_branch}, {else_branch})",
                lp = self.lang_path,
                condition = self.pax_expression(ternary.condition()),
                then_branch = self.pax_expression(ternary.then_branch()),
                else_branch = self.pax_expression(ternary.else_branch()),
            ),
            PaxExpression::NullCoalesce(null_coalesce) => format!(
                "{lp}::PaxExpression::null_coalesce({lhs}, {rhs})",
                lp = self.lang_path,
                lhs = self.pax_expression(null_coalesce.lhs()),
                rhs = self.pax_expression(null_coalesce.rhs()),
            ),
        }
    }

    fn pax_primary(&self, primary: &PaxPrimary) -> String {
        match primary {
            PaxPrimary::Literal(value) => format!(
                "{lp}::PaxPrimary::Literal({value})",
                lp = self.lang_path,
                value = self.pax_value(value),
            ),
            PaxPrimary::Grouped(expression, unit) => format!(
                "{lp}::PaxPrimary::Grouped(Box::new({expression}), {unit})",
                lp = self.lang_path,
                expression = self.pax_expression(expression),
                unit = self.option(unit, |value| self.pax_unit(value)),
            ),
            PaxPrimary::Identifier(identifier, accessors) => format!(
                "{lp}::PaxPrimary::Identifier({identifier}, {accessors})",
                lp = self.lang_path,
                identifier = self.pax_identifier(identifier),
                accessors = self.vec(accessors, |accessor| self.pax_accessor(accessor)),
            ),
            PaxPrimary::Object(entries) => format!(
                "{lp}::PaxPrimary::Object({entries})",
                lp = self.lang_path,
                entries = self.vec(entries, |(key, value)| format!(
                    "({}, {})",
                    rust_string(key),
                    self.pax_expression(value)
                )),
            ),
            PaxPrimary::FunctionOrEnum(scope, name, args) => format!(
                "{lp}::PaxPrimary::FunctionOrEnum({scope}, {name}, {args})",
                lp = self.lang_path,
                scope = rust_string(scope),
                name = rust_string(name),
                args = self.vec(args, |arg| self.pax_expression(arg)),
            ),
            PaxPrimary::Range(start, end) => format!(
                "{lp}::PaxPrimary::Range({start}, {end})",
                lp = self.lang_path,
                start = self.pax_expression(start),
                end = self.pax_expression(end),
            ),
            PaxPrimary::Tuple(elements) => format!(
                "{lp}::PaxPrimary::Tuple({elements})",
                lp = self.lang_path,
                elements = self.vec(elements, |element| self.pax_expression(element)),
            ),
            PaxPrimary::List(elements) => format!(
                "{lp}::PaxPrimary::List({elements})",
                lp = self.lang_path,
                elements = self.vec(elements, |element| self.pax_expression(element)),
            ),
        }
    }

    fn pax_unit(&self, unit: &PaxUnit) -> String {
        let variant = match unit {
            PaxUnit::Percent => "Percent",
            PaxUnit::Pixels => "Pixels",
            PaxUnit::Radians => "Radians",
            PaxUnit::Degrees => "Degrees",
            PaxUnit::Milliseconds => "Milliseconds",
            PaxUnit::Seconds => "Seconds",
            PaxUnit::Frames => "Frames",
        };
        format!("{lp}::PaxUnit::{variant}", lp = self.lang_path)
    }

    fn pax_accessor(&self, accessor: &PaxAccessor) -> String {
        match accessor {
            PaxAccessor::Tuple(index) => format!(
                "{lp}::PaxAccessor::Tuple({index}usize)",
                lp = self.lang_path
            ),
            PaxAccessor::List(expression) => format!(
                "{lp}::PaxAccessor::List({expression})",
                lp = self.lang_path,
                expression = self.pax_expression(expression),
            ),
            PaxAccessor::Struct(field) => format!(
                "{lp}::PaxAccessor::Struct({field})",
                lp = self.lang_path,
                field = rust_string(field),
            ),
        }
    }

    fn pax_identifier(&self, identifier: &pax_language::interpreter::PaxIdentifier) -> String {
        format!(
            "{lp}::PaxIdentifier::new({name})",
            lp = self.lang_path,
            name = rust_str(&identifier.name),
        )
    }

    fn pax_value(&self, value: &PaxValue) -> String {
        match value {
            PaxValue::Bool(value) => format!("{api}::PaxValue::Bool({value})", api = self.api_path),
            PaxValue::Numeric(value) => format!(
                "{api}::PaxValue::Numeric({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
            PaxValue::String(value) => format!(
                "{api}::PaxValue::String({value})",
                api = self.api_path,
                value = rust_string(value),
            ),
            PaxValue::Size(value) => format!(
                "{api}::PaxValue::Size({value})",
                api = self.api_path,
                value = self.size(value),
            ),
            PaxValue::Percent(value) => format!(
                "{api}::PaxValue::Percent({value})",
                api = self.api_path,
                value = self.percent(value),
            ),
            PaxValue::Color(value) => format!(
                "{api}::PaxValue::Color(Box::new({value}))",
                api = self.api_path,
                value = self.color(value),
            ),
            PaxValue::Rotation(value) => format!(
                "{api}::PaxValue::Rotation({value})",
                api = self.api_path,
                value = self.rotation(value),
            ),
            PaxValue::Duration(value) => format!(
                "{api}::PaxValue::Duration({value})",
                api = self.api_path,
                value = self.duration(value),
            ),
            PaxValue::PathElement(value) => format!(
                "{api}::PaxValue::PathElement(Box::new({value}))",
                api = self.api_path,
                value = self.path_element(value),
            ),
            PaxValue::Option(value) => match value.as_ref() {
                Some(value) => format!(
                    "{api}::PaxValue::Option(Box::new(Some({value})))",
                    api = self.api_path,
                    value = self.pax_value(value),
                ),
                None => format!(
                    "{api}::PaxValue::Option(Box::new(None))",
                    api = self.api_path
                ),
            },
            PaxValue::Vec(values) => format!(
                "{api}::PaxValue::Vec({values})",
                api = self.api_path,
                values = self.vec(values, |value| self.pax_value(value)),
            ),
            PaxValue::Range(start, end) => format!(
                "{api}::PaxValue::Range(Box::new({start}), Box::new({end}))",
                api = self.api_path,
                start = self.pax_value(start),
                end = self.pax_value(end),
            ),
            PaxValue::Object(entries) => format!(
                "{api}::PaxValue::Object({entries})",
                api = self.api_path,
                entries = self.vec(entries, |(key, value)| format!(
                    "({}, {})",
                    rust_string(key),
                    self.pax_value(value)
                )),
            ),
            PaxValue::Enum(value) => {
                let (scope, variant, values) = value.as_ref();
                format!(
                    "{api}::PaxValue::Enum(Box::new(({scope}, {variant}, {values})))",
                    api = self.api_path,
                    scope = rust_string(scope),
                    variant = rust_string(variant),
                    values = self.vec(values, |value| self.pax_value(value)),
                )
            }
        }
    }

    fn numeric(&self, value: &Numeric) -> String {
        let (variant, literal) = match value {
            Numeric::I8(value) => ("I8", format!("{value}i8")),
            Numeric::I16(value) => ("I16", format!("{value}i16")),
            Numeric::I32(value) => ("I32", format!("{value}i32")),
            Numeric::I64(value) => ("I64", format!("{value}i64")),
            Numeric::U8(value) => ("U8", format!("{value}u8")),
            Numeric::U16(value) => ("U16", format!("{value}u16")),
            Numeric::U32(value) => ("U32", format!("{value}u32")),
            Numeric::U64(value) => ("U64", format!("{value}u64")),
            Numeric::F64(value) => ("F64", f64_literal(*value)),
            Numeric::F32(value) => ("F32", f32_literal(*value)),
            Numeric::ISize(value) => ("ISize", format!("{value}isize")),
            Numeric::USize(value) => ("USize", format!("{value}usize")),
        };
        format!("{api}::Numeric::{variant}({literal})", api = self.api_path)
    }

    fn size(&self, value: &Size) -> String {
        match value {
            Size::Pixels(value) => format!(
                "{api}::Size::Pixels({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
            Size::Percent(value) => format!(
                "{api}::Size::Percent({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
            Size::Combined(pixels, percent) => format!(
                "{api}::Size::Combined({pixels}, {percent})",
                api = self.api_path,
                pixels = self.numeric(pixels),
                percent = self.numeric(percent),
            ),
        }
    }

    fn percent(&self, value: &Percent) -> String {
        format!(
            "{api}::Percent({value})",
            api = self.api_path,
            value = self.numeric(&value.0),
        )
    }

    fn rotation(&self, value: &Rotation) -> String {
        match value {
            Rotation::Radians(value) => format!(
                "{api}::Rotation::Radians({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
            Rotation::Degrees(value) => format!(
                "{api}::Rotation::Degrees({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
            Rotation::Percent(value) => format!(
                "{api}::Rotation::Percent({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
        }
    }

    fn duration(&self, value: &Duration) -> String {
        match value {
            Duration::Frames(value) => format!(
                "{api}::Duration::Frames({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
            Duration::Milliseconds(value) => format!(
                "{api}::Duration::Milliseconds({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
            Duration::Seconds(value) => format!(
                "{api}::Duration::Seconds({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
        }
    }

    fn color_channel(&self, value: &ColorChannel) -> String {
        match value {
            ColorChannel::Rotation(value) => format!(
                "{api}::ColorChannel::Rotation({value})",
                api = self.api_path,
                value = self.rotation(value),
            ),
            ColorChannel::Integer(value) => format!(
                "{api}::ColorChannel::Integer({value}u8)",
                api = self.api_path
            ),
            ColorChannel::Percent(value) => format!(
                "{api}::ColorChannel::Percent({value})",
                api = self.api_path,
                value = self.numeric(value),
            ),
        }
    }

    fn color(&self, value: &Color) -> String {
        match value {
            Color::rgb(r, g, b) => format!(
                "{api}::Color::rgb({r}, {g}, {b})",
                api = self.api_path,
                r = self.color_channel(r),
                g = self.color_channel(g),
                b = self.color_channel(b),
            ),
            Color::rgba(r, g, b, a) => format!(
                "{api}::Color::rgba({r}, {g}, {b}, {a})",
                api = self.api_path,
                r = self.color_channel(r),
                g = self.color_channel(g),
                b = self.color_channel(b),
                a = self.color_channel(a),
            ),
            Color::hsl(h, s, l) => format!(
                "{api}::Color::hsl({h}, {s}, {l})",
                api = self.api_path,
                h = self.rotation(h),
                s = self.color_channel(s),
                l = self.color_channel(l),
            ),
            Color::hsla(h, s, l, a) => format!(
                "{api}::Color::hsla({h}, {s}, {l}, {a})",
                api = self.api_path,
                h = self.rotation(h),
                s = self.color_channel(s),
                l = self.color_channel(l),
                a = self.color_channel(a),
            ),
            Color::SLATE => self.color_const("SLATE"),
            Color::GRAY => self.color_const("GRAY"),
            Color::ZINC => self.color_const("ZINC"),
            Color::NEUTRAL => self.color_const("NEUTRAL"),
            Color::STONE => self.color_const("STONE"),
            Color::RED => self.color_const("RED"),
            Color::ORANGE => self.color_const("ORANGE"),
            Color::AMBER => self.color_const("AMBER"),
            Color::YELLOW => self.color_const("YELLOW"),
            Color::LIME => self.color_const("LIME"),
            Color::GREEN => self.color_const("GREEN"),
            Color::EMERALD => self.color_const("EMERALD"),
            Color::TEAL => self.color_const("TEAL"),
            Color::CYAN => self.color_const("CYAN"),
            Color::SKY => self.color_const("SKY"),
            Color::BLUE => self.color_const("BLUE"),
            Color::INDIGO => self.color_const("INDIGO"),
            Color::VIOLET => self.color_const("VIOLET"),
            Color::PURPLE => self.color_const("PURPLE"),
            Color::FUCHSIA => self.color_const("FUCHSIA"),
            Color::PINK => self.color_const("PINK"),
            Color::ROSE => self.color_const("ROSE"),
            Color::BLACK => self.color_const("BLACK"),
            Color::WHITE => self.color_const("WHITE"),
            Color::TRANSPARENT => self.color_const("TRANSPARENT"),
            Color::NONE => self.color_const("NONE"),
        }
    }

    fn color_const(&self, variant: &str) -> String {
        format!("{api}::Color::{variant}", api = self.api_path)
    }

    fn path_element(&self, value: &PathElement) -> String {
        match value {
            PathElement::Empty => format!("{api}::PathElement::Empty", api = self.api_path),
            PathElement::Point(x, y) => format!(
                "{api}::PathElement::Point({x}, {y})",
                api = self.api_path,
                x = self.size(x),
                y = self.size(y),
            ),
            PathElement::Line => format!("{api}::PathElement::Line", api = self.api_path),
            PathElement::Quadratic(x, y) => format!(
                "{api}::PathElement::Quadratic({x}, {y})",
                api = self.api_path,
                x = self.size(x),
                y = self.size(y),
            ),
            PathElement::Cubic(a, b, c, d) => format!(
                "{api}::PathElement::Cubic({a}, {b}, {c}, {d})",
                api = self.api_path,
                a = self.size(a),
                b = self.size(b),
                c = self.size(c),
                d = self.size(d),
            ),
            PathElement::Close => format!("{api}::PathElement::Close", api = self.api_path),
        }
    }

    fn option<T>(&self, value: &Option<T>, f: impl FnOnce(&T) -> String) -> String {
        match value {
            Some(value) => format!("Some({})", f(value)),
            None => "None".to_string(),
        }
    }

    fn vec<T>(&self, values: &[T], mut f: impl FnMut(&T) -> String) -> String {
        let mut output = String::from("vec![");
        for value in values {
            output.push_str(&f(value));
            output.push(',');
        }
        output.push(']');
        output
    }
}

fn rust_str(value: &str) -> String {
    format!("{value:?}")
}

fn rust_string(value: &str) -> String {
    format!("{}.to_string()", rust_str(value))
}

fn f64_literal(value: f64) -> String {
    if value.is_nan() {
        "f64::NAN".to_string()
    } else if value == f64::INFINITY {
        "f64::INFINITY".to_string()
    } else if value == f64::NEG_INFINITY {
        "f64::NEG_INFINITY".to_string()
    } else {
        let mut output = String::new();
        write!(&mut output, "{value:?}").unwrap();
        output
    }
}

fn f32_literal(value: f32) -> String {
    if value.is_nan() {
        "f32::NAN".to_string()
    } else if value == f32::INFINITY {
        "f32::INFINITY".to_string()
    } else if value == f32::NEG_INFINITY {
        "f32::NEG_INFINITY".to_string()
    } else {
        let mut output = String::new();
        write!(&mut output, "{value:?}").unwrap();
        output
    }
}
