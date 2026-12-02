//! Exposes Cursor services outside the Agent loop.

pub mod account;
pub mod analytics;
pub mod auto_router;
pub mod blob_sync;
pub mod commit_message;
pub mod compatibility;
pub mod context_sync;
pub mod conversation_title;
pub(crate) mod entitlement;
pub mod knowledge;
pub mod model_catalog;
pub mod observability;
pub(crate) mod official_catalog;
pub mod review;
pub mod server_config;
pub mod tab;
pub(crate) mod tab_fim;
pub mod usage;
