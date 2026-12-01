use serde_json::Value;
use std::error::Error;
use std::io;

#[path = "../versioning.rs"]
mod versioning;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("supports") {
        return Ok(());
    }
    if !args.is_empty() {
        return Err("expected mdBook JSON on stdin, or supports <renderer>".into());
    }

    let [_context, mut book]: [Value; 2] = serde_json::from_reader(io::stdin().lock())?;
    let version = versioning::current_version()?;
    expand_chapters(&mut book, &version);
    serde_json::to_writer(io::stdout().lock(), &book)?;
    Ok(())
}

fn expand_chapters(value: &mut Value, version: &str) {
    match value {
        Value::Object(object) => {
            if let Some(Value::String(content)) = object
                .get_mut("Chapter")
                .and_then(|chapter| chapter.get_mut("content"))
            {
                *content = versioning::expand(content, version);
            }
            for value in object.values_mut() {
                expand_chapters(value, version);
            }
        }
        Value::Array(values) => {
            for value in values {
                expand_chapters(value, version);
            }
        }
        _ => {}
    }
}
