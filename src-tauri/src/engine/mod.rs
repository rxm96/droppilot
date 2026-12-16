//! Phase 3: the watch/claim/priority engine, ported from the pure functions in
//! `src/renderer/shared/{domain,hooks/watch,hooks/inventory,hooks/priority}`.
//! See `docs/watch-engine.md`. The orchestration loop that drives these comes later.

pub mod alerts;
pub mod channels;
pub mod claim;
pub mod commands;
pub mod effects;
pub mod farm_plan;
pub mod inputs;
pub mod inventory;
pub mod policy;
pub mod priority;
pub mod rules;
pub mod runtime;
pub mod snapshot;
pub mod stall;
pub mod state;
pub mod target;
pub mod timers;
pub mod watch_engine;
pub mod watch_session;

use crate::twitch::service::InventoryItem;
use rules::Category;

/// An inventory item with its bucket (`WithCategory` in the TS hooks).
#[derive(Debug, Clone, PartialEq)]
pub struct WithCategory {
    pub item: InventoryItem,
    pub category: Category,
}

/// The channel being watched (`WatchingState` without the `null`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watching {
    pub id: String,
    pub name: String,
    pub game: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<String>,
}
