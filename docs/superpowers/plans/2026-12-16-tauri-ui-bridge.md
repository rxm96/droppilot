# Plan: Oberfläche an die Rust-Engine anschließen (Phase 4)

Spec: `docs/superpowers/specs/2026-12-16-tauri-rewrite-design.md`.
Vorher: `docs/superpowers/plans/2026-12-16-tauri-engine-loop.md` (Engine-Loop, fertig).

## Ziel

Dieselbe React-Oberfläche läuft in Electron (unverändert) und in Tauri. In Tauri
entscheidet nur die Rust-Engine, die React-Seite zeigt an und schickt Befehle.
Die Electron-App auf `main` bleibt auslieferbar.

## Aufbau

1. **Build:** `vite.tauri.config.ts` baut nur den Renderer nach `dist/tauri-ui`
   (ohne die Electron-Plugins). `tauri.conf.json` zeigt darauf; `npm run tauri:dev`
   und `npm run tauri:build` starten den Tauri-Weg.
2. **Brücke:** `src/renderer/shared/platform/tauriBridge.ts` baut ein Objekt mit
   genau der Form von `window.electronAPI` (`ElectronAPI`) aus `invoke` und `listen`
   (`@tauri-apps/api`). `main.tsx` setzt es nur, wenn `__TAURI_INTERNALS__` da ist.
   Die Übersetzung (Kanalnamen, Argumente) steckt in reinen Funktionen mit Tests.
3. **Rust-App-Schicht** (`src-tauri/src/app/`):
   - `AppState`: Speicher (settings/stats/session), `TwitchService`, Tracker,
     User-PubSub, `EngineHandle`.
   - Tauri-Befehle mit denselben Namen wie die Electron-IPC-Kanäle
     (`settings/get` wird `settings_get` usw.). Einstellungen werden im Renderer
     mit `settingsSchema.ts` normalisiert (wie heute im Main-Prozess) und in Rust
     nur gespeichert.
   - Die Engine startet beim App-Start und läuft auch ohne Fenster weiter.
     Nach jedem `settle` geht ein Snapshot als Event `engine://snapshot` raus.
     Notices (Minuten, Claims) zählt Rust selbst in `stats.json`.
4. **Snapshot:** `EngineSnapshot` (serde, camelCase) mit allem, was die
   Oberfläche heute aus den Engine-Hooks liest: Inventar, Kampagnen, Watching,
   Ziel-Spiel, Ziel-Drops, `activeDropInfo`, Kanäle, Watch-Statistik, nächste
   Inventar-Prüfung, Entscheidung/Suppression/Cooldowns, Autopilot-Zustand.
5. **Renderer-Schnitt:** `useAppModel` holt seine Engine-Werte aus einem Hook
   `useEngine()`. In Electron ist das der heutige Code, unverändert verschoben
   (`useLocalEngine`). In Tauri ist es `useBackendEngine`: Snapshot lesen,
   Befehle per `invoke("engine_command")` schicken. Welcher Hook läuft, steht beim
   Laden des Moduls fest, also bleibt die Hook-Reihenfolge stabil.

## Schritte (je ein Commit, `npm run lint`, `format:check`, `typecheck`, `test`, `cargo test`, `clippy` grün)

1. Build-Weg und Brücke für die einfachen Kanäle (settings, stats, auth/session,
   app/version, Fenster, openExternal).
2. Rust-App-Schicht mit Speicher, Befehlen und Engine-Start, Snapshot-Event.
3. Snapshot-Typ in Rust und TS, Mapping-Tests.
4. `useEngine()`-Schnitt im Renderer, Electron-Pfad unverändert.
5. Login im Tauri-Fenster aus dem Spike übernehmen.

## Lücken nach Phase 4 (bewusst später)

- OS-Benachrichtigungen und Webhooks bei geschlossenem Fenster (heute im Renderer).
- Updater (Phase 5).
