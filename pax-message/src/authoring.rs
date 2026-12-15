//! Project design-server transactions for authored template instances.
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

/// An authored element identified within one mounted template revision.
/// Repeated occurrences of the same tag share this identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Component that owns the template.
    pub owner: String,
    /// Template-local node ID, distinct from a runtime occurrence ID.
    pub node: usize,
    /// Expected component name at the authored location.
    pub kind: String,
    /// Logic and template versions observed when resolving this target.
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
    /// Wrap two adjacent siblings in a full-size geometric `Mask`. The commit
    /// target supplies the content and `mask` supplies the second child,
    /// independent of their original stacking order. Both targets must be
    /// distinct and share the same template owner and source stamp.
    ///
    /// Requires the compiled standard Mask and a pair separated only by
    /// whitespace at the template root or within standard Groups and Frames
    /// with explicit inline width and height.
    Mask { mask: Target },
}

/// Describe the target to obtain its file version, then commit against that
/// version. Give each new operation a fresh ID and reuse it only for retries.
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
    /// Before an external edit, retain a short-lived snapshot of the component's
    /// project-owned .pax source. The owner can identify an empty template.
    Checkpoint {
        owner: String,
        stamp: SourceStamp,
    },
    /// Register undo for one external edit after its source reloads. Supply
    /// the full Git blob SHA-1 IDs reported before and after the same edit.
    /// This request never writes the file or triggers another reload.
    RecordExternal {
        id: String,
        ticket: String,
        before: String,
        after: String,
    },
}

/// Source transaction result. A successful save can precede activation in
/// the guest. Wait for the returned stamp before restoring a selection.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Reply {
    /// Opaque single-use ticket and canonical absolute path of its template.
    Checkpoint {
        ticket: String,
        path: String,
    },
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
    /// A changed file yields an edit ID for undo. After a structural edit
    /// `selection` identifies the result. After undo, `restored` identifies
    /// the revision in which the prior selection can be recovered.
    Saved {
        edit: Option<String>,
        /// Select the edited instance, its copy or the new Mask once this
        /// source revision is live.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<Target>,
        /// On undo, a client with its own pre-edit selection can restore that
        /// selection once the matching source revision has mounted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        restored: Option<SourceStamp>,
    },
    Failed {
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_commit_keeps_both_authored_targets_and_their_roles() {
        let value = serde_json::json!({
            "action": "commit", "id": "first", "source_version": "version",
            "target": {"owner":"Page", "node":3, "kind":"Rectangle", "stamp":{"logic":"L", "version":9}},
            "change": {"mask":{"mask":{"owner":"Page", "node":1, "kind":"Path", "stamp":{"logic":"L", "version":9}}}}
        });
        let request: Request = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(&request, Request::Commit {
            target, change: Change::Mask { mask }, ..
        } if target.node == 3 && mask.node == 1));
        assert_eq!(serde_json::to_value(request).unwrap(), value);
    }

    #[test]
    fn saved_without_a_selection_preserves_the_original_wire_format() {
        let value = serde_json::json!({"result":"saved","edit":"first"});
        let reply: Reply = serde_json::from_value(value.clone()).unwrap();
        assert!(matches!(
            reply,
            Reply::Saved {
                selection: None,
                restored: None,
                ..
            }
        ));
        assert_eq!(serde_json::to_value(reply).unwrap(), value);
    }
}
