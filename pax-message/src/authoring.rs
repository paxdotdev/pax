//! Project design-server transactions for settings authored on a template instance.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ENDPOINT: &str = "/_pax/authoring";
pub const CHECK_PREVIEW_ENDPOINT: &str = "/_pax/preview/check";
/// Local authoring grants live in the workstation registry, outside served project files.
pub fn credential_file(dev_registry: &std::path::Path, port: u16) -> std::path::PathBuf {
    dev_registry
        .join("authoring")
        .join(format!("server-{port}.json"))
}

/// Local project identity and bearer credential published by the development server.
#[derive(Serialize, Deserialize)]
pub struct LocalGrant {
    pub project: std::path::PathBuf,
    pub secret: String,
}

/// Logic revision and template version against which the editor read a definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceStamp {
    pub logic: String,
    pub version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub owner: String,
    pub node: usize,
    pub kind: String,
    pub stamp: SourceStamp,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PropertyHint {
    pub label: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub unit: Option<String>,
    pub hidden: bool,
    /// Zero-argument Pax enum literals offered in the popup.
    pub choices: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ComponentHints {
    pub effect: bool,
    /// Optional source element types this effect accepts in its slot.
    pub applies_to: Vec<String>,
    pub properties: BTreeMap<String, PropertyHint>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// A Pax literal or an expression prefixed with the inspector's equals sign.
    Set { property: String, entry: String },
    /// Remove the inline assignment and inherit the next applicable setting.
    Remove { property: String },
    /// Wrap the selected source range with a declared effect component.
    Wrap { effect: String },
    /// Apply one gesture to x, y, width, height or rotate using Pax literals.
    /// With duplicate set, edit a new sibling above the original. An empty
    /// set of settings then makes an in-place copy of the complete subtree.
    /// Wait for the revision in the returned selection to mount before
    /// selecting the edited instance or its copy.
    Transform {
        settings: BTreeMap<String, String>,
        duplicate: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    Describe {
        target: Target,
    },
    Commit {
        id: String,
        target: Target,
        source_version: String,
        change: Change,
    },
    Undo {
        id: String,
        edit: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Reply {
    Described {
        source_version: String,
        /// Exact inline settings on this tag, before evaluating bindings.
        #[serde(default)]
        inline_settings: BTreeMap<String, String>,
        /// Property supplied by the tag's body, if any.
        #[serde(default)]
        body_property: Option<String>,
        hints: BTreeMap<String, PropertyHint>,
        /// All declared wrappers, including ones that can already surround the selection.
        #[serde(default)]
        declared_effects: Vec<String>,
        /// Wrappers that can be added to this source element.
        effects: Vec<String>,
    },
    Saved {
        edit: Option<String>,
        /// Select the edited instance or its copy once this source revision is live.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<Target>,
    },
    Failed {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_without_a_selection_preserves_the_original_wire_format() {
        let value = serde_json::json!({"result":"saved","edit":"first"});
        let reply: Reply = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(
            reply,
            Reply::Saved {
                selection: None,
                ..
            }
        ));
        assert_eq!(serde_json::to_value(reply).unwrap(), value);
    }
}
