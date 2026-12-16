//! Phase 2: the Twitch layer ported from `src/main/twitch` (see
//! docs/superpowers/specs/2026-12-16-tauri-rewrite-design.md).
//! Not wired into the app yet; the engine (phase 3) will drive it.

pub mod client;
pub mod errors;
pub mod js;
pub mod playlist;
pub mod profile;
pub mod pubsub_ws;
pub mod service;
pub mod session;
pub mod tracker;
pub mod user_pubsub;
pub mod utils;
