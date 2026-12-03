//! On-demand scene inspection for an independently running designtime guest.
//! Coordinates are logical points relative to the guest viewport. Occurrence IDs
//! belong to this mounted runtime. Authored identities belong to its manifest.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SceneQuery {
    /// Root when omitted. A nested scope addresses one live component occurrence.
    pub scope: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_anchor: Option<SceneNode>,
    /// Authored path from the root to the current component, used to recover after remount.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope_path: Vec<SceneNode>,
    /// Project-declared slotted effects remain inspectable when rendering a fallback.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effect_types: Vec<String>,
    /// Isolate this scope in the live guest, or restore the full scene at root.
    /// Passive inspection leaves the current presentation alone.
    #[serde(default)]
    pub present_scope: bool,
    pub point: Option<[f64; 2]>,
    /// Navigate the scrollers under this viewport point while the host owns pointer input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll_delta: Option<[f64; 2]>,
    pub selected: Option<u32>,
    pub effect: Option<u32>,
    /// Authored identities allow a unique occurrence to be recovered after reload.
    #[serde(default)]
    pub selected_anchor: Option<SceneNode>,
    #[serde(default)]
    pub effect_anchor: Option<SceneNode>,
    /// Request the typed inspector rows as well as the current outlines.
    pub properties: bool,
    /// Transient numeric feedback for a literal on this occurrence. Disk edits use the design server.
    #[serde(default)]
    pub preview: Option<NumericPreview>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NumericPreview {
    pub occurrence: u32,
    pub revision: usize,
    pub property: String,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneNode {
    pub occurrence: u32,
    pub name: String,
    /// Canonical identity of this node's own component definition.
    #[serde(default)]
    pub component: String,
    pub user_id: Option<String>,
    pub owner: String,
    pub template_node: Option<usize>,
    pub source: Option<String>,
    pub source_line: Option<usize>,
    pub can_enter: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneProperty {
    pub name: String,
    pub type_name: String,
    pub value: Option<String>,
    #[serde(default)]
    pub rgba: Option<[u8; 4]>,
    pub authored: Option<String>,
    pub origin: String,
    pub formula: bool,
}

pub type Outline = Vec<[[f64; 2]; 2]>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneSnapshot {
    pub revision: usize,
    #[serde(default)]
    pub source_stamp: Option<crate::authoring::SourceStamp>,
    pub scope: SceneNode,
    pub hit: Option<SceneNode>,
    pub selected: Option<SceneNode>,
    pub inspected: Option<SceneNode>,
    pub hover_outline: Outline,
    pub selection_outline: Outline,
    pub effects: Vec<SceneNode>,
    pub properties: Vec<SceneProperty>,
}
