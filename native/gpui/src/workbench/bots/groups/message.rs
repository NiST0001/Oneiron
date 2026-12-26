//! Stored rows have a sequence number; live speakers fill in stage and session as they start.
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Message {
    pub(crate) seq: Option<u64>,
    pub(crate) bot_id: Option<String>,
    pub(crate) text: String,
    pub(crate) thinking: String,
    pub(crate) stage: String,
    pub(crate) tool: String,
    pub(crate) cwd: String,
    pub(crate) session_path: String,
    pub(super) name: String,
    pub(super) notice: u8,
    pub(super) round: Option<u64>,
    pub(super) retry: Option<Retry>,
    pub(super) quote: Option<Quote>,
    pub(super) attachments: Vec<Attachment>,
}

// Retry uses the row sequence; the original assignment stays with the service.
#[derive(Deserialize)]
pub(super) struct Retry {}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Quote {
    pub(super) seq: Option<u64>,
    pub(super) name: String,
    pub(super) text: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Attachment {
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) kind: String,
}
