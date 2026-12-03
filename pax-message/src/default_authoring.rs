//! Source transactions for the active component or primitive definition.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range};

/// Loopback project design-server route for definition-level edits.
pub const ENDPOINT: &str = "/_pax/authoring/defaults";

pub use crate::authoring::{credential_file, LocalGrant, SourceStamp};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
/// Read or change a declaring type by its canonical manifest identity.
pub enum Request {
    Describe {
        owner: String,
    },
    Commit {
        id: String,
        owner: String,
        stamp: SourceStamp,
        source_version: String,
        property: String,
        change: Change,
    },
    Undo {
        id: String,
        edit: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Exact Pax RHS, including the braces of a formula.
    Set(String),
    /// A property-panel literal or a spreadsheet-style formula starting with `=`.
    Entry(String),
    Remove,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
/// Source information for one eligible public input. Byte ranges are half-open
/// offsets into the original UTF-8 file at the returned source version.
pub struct Field {
    pub property_type: String,
    pub read_only_reason: Option<String>,
    pub origin: Origin,
    /// Authored Pax text, including expression braces. Rust-only defaults have no RHS.
    pub rhs: Option<String>,
    /// RGBA channels for a source-declared color literal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rgba: Option<[u8; 4]>,
    pub value_range: Option<Range<usize>>,
    pub declaration_range: Option<Range<usize>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
/// How the component supplies this input in the absence of a caller assignment.
pub enum Origin {
    Rust,
    Literal,
    Formula,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
/// Definition metadata or the result of a revision-checked source transaction.
pub enum Reply {
    Described {
        owner: String,
        path: String,
        form: String,
        stamp: SourceStamp,
        source_version: String,
        read_only_reason: Option<String>,
        properties: BTreeMap<String, Field>,
        #[serde(default)]
        hints: BTreeMap<String, crate::authoring::PropertyHint>,
    },
    Saved {
        edit: Option<String>,
        source_version: String,
        activation: Activation,
    },
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// How the saved source becomes visible to the running development instance.
pub enum Activation {
    TemplateReload,
    Rebuild,
    RestartRequired,
    Unchanged,
}
