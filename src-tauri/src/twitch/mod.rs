//! Phase 2: the Twitch layer ported from `src/main/twitch` (see
//! docs/superpowers/specs/2026-12-16-tauri-rewrite-design.md).
//! Not wired into the app yet; the engine (phase 3) will drive it.

pub mod auth;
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

/// Live check against Twitch with a real login, for the parity test on Windows.
/// Works on a temp copy of `session.json`, so the Electron app's file is never
/// changed. Prints counts only, no tokens:
/// `DROPPILOT_LEGACY_DIR=%APPDATA%\droppilot cargo test live_probe -- --ignored --nocapture`
#[cfg(test)]
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_probe() {
    use std::sync::Arc;

    let legacy = std::path::PathBuf::from(
        std::env::var("DROPPILOT_LEGACY_DIR").expect("set DROPPILOT_LEGACY_DIR"),
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        legacy.join(crate::storage::SESSION_FILE),
        dir.path().join(crate::storage::SESSION_FILE),
    )
    .unwrap();
    let sessions = session::SessionStore::new(dir.path());
    let env = profile::ProfileEnv::from_env();
    let client = client::TwitchClient::new(sessions.clone(), env);
    println!("client id: {}", client.profile().client_id);
    println!("revalidate: {:?}", client.revalidate_session().await);
    let service = Arc::new(service::TwitchService::new(client));
    let me = service.profile().await.expect("profile");
    println!("user: {} ({})", me.login, me.id);

    let bundle = service.inventory_bundle().await.expect("inventory");
    let claimable = bundle.items.iter().filter(|i| i.is_claimable).count();
    println!(
        "inventory: {} drops, {} campaigns, {} claimable",
        bundle.items.len(),
        bundle.campaigns.len(),
        claimable
    );
    let game = bundle
        .items
        .iter()
        .find(|i| i.status != utils::InventoryStatus::Claimed)
        .map(|i| i.game.clone());
    let Some(game) = game else {
        println!("no open drops: skipping channels and watch ping");
        return;
    };
    let tracker = tracker::ChannelTracker::new(service.clone(), tracker::TrackerOptions::default());
    let channels = tracker.channels_for_game(&game).await.expect("channels");
    println!("channels for {game}: {}", channels.len());
    if let Some(ch) = channels.first() {
        println!(
            "watch ping {}: {:?}",
            ch.login,
            service
                .send_watch_ping(&ch.login, false)
                .await
                .map(|_| "ok")
        );
        println!("drop progress: {:?}", service.drop_progress(&ch.id).await);
    }
    let pubsub =
        user_pubsub::UserPubSub::start(sessions, reqwest::Client::new(), Default::default());
    tokio::time::sleep(std::time::Duration::from_secs(8)).await;
    println!("tracker: {:?}", tracker.status().connection_state);
    let s = pubsub.status();
    println!(
        "user pubsub: {:?}, listening={}, error={:?}",
        s.connection_state, s.listening, s.last_error_message
    );
}
