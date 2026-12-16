//! Phase 3: the watch/claim/priority engine, ported from the pure functions in
//! `src/renderer/shared/{domain,hooks/watch,hooks/inventory,hooks/priority}`.
//! See `docs/watch-engine.md`. The orchestration loop that drives these comes later.

pub mod policy;
pub mod rules;
pub mod watch_engine;

use crate::twitch::service::InventoryItem;
use rules::Category;

/// An inventory item with its bucket (`WithCategory` in the TS hooks).
#[derive(Debug, Clone, PartialEq)]
pub struct WithCategory {
    pub item: InventoryItem,
    pub category: Category,
}
