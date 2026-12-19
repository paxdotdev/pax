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
    /// Include the active component's mounted template hierarchy.
    #[serde(default)]
    pub hierarchy: bool,
    /// Include projected corners and hit-test metadata for each row. Implies `hierarchy`.
    #[serde(default, alias = "snap_candidates")]
    pub include_geometry: bool,
    /// Temporary layout for one pointer gesture. Omit on the next query to restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform_preview: Option<TransformPreview>,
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

/// Viewport corners in local top-left, top-right, bottom-right, bottom-left order.
pub type SceneQuad = [[f64; 2]; 4];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TransformPreview {
    pub occurrence: u32,
    pub revision: usize,
    /// The same length and angle literals that will be sent to the design server.
    pub settings: Vec<(String, String)>,
}

/// Runtime flags for one mounted occurrence, independent of its projected bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneHitTest {
    /// The occurrence is a component whose implementation has its own subtree.
    pub is_component: bool,
    /// The instance itself is transparent to raycasting.
    pub invisible_to_raycasting: bool,
    /// Current value of the optional `_raycastable` property.
    pub raycastable_override: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneRow {
    pub node: SceneNode,
    pub depth: usize,
    /// Viewport corners when geometry was requested and projection succeeded.
    pub quad: Option<SceneQuad>,
    /// Present on geometry queries, including rows without a usable projection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_test: Option<SceneHitTest>,
}

/// Geometry for editing the selected occurrence in its parent's layout space.
/// Lengths carry both components as [pixels, percent] with 100 meaning 100%.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneGeometry {
    pub quad: SceneQuad,
    /// Parent after ancestor scrolling, padding and any container-assigned frame.
    pub parent_quad: SceneQuad,
    pub bounds: [f64; 2],
    pub parent_bounds: [f64; 2],
    pub x: Option<[f64; 2]>,
    pub y: Option<[f64; 2]>,
    pub width: Option<[f64; 2]>,
    pub height: Option<[f64; 2]>,
    pub anchor_x: Option<[f64; 2]>,
    pub anchor_y: Option<[f64; 2]>,
    /// Preserve the units of zero-valued x, y, width and height.
    pub percent: [bool; 4],
    pub rotate: f64,
    pub rotate_unit: String,
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hierarchy: Option<Vec<SceneRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<SceneGeometry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_is_opt_in_and_accepts_the_previous_request_name() {
        let mut request = serde_json::json!({ "properties": false, "hierarchy": true });
        let parse = |request| serde_json::from_value::<SceneQuery>(request).unwrap();
        assert!(!parse(request.clone()).include_geometry);
        request["snap_candidates"] = true.into();
        let query = parse(request);
        assert!(query.include_geometry);
        let encoded = serde_json::to_value(query).unwrap();
        assert_eq!(encoded["include_geometry"], true);
        assert!(encoded.get("snap_candidates").is_none());
        assert!(parse(encoded).include_geometry);
    }
}
