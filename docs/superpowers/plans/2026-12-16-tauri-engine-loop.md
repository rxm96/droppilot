# Plan: Engine-Loop in Rust (Phase 3, Teil 2)

Spec: `docs/superpowers/specs/2026-12-16-tauri-rewrite-design.md`.

## Stand

Die reinen Funktionen sind portiert und getestet (`src-tauri/src/engine/*`):
Regeln, Kanal-Allowlist und Autopilot, Suppression-Reducer, Cooldowns und Retarget,
Stall Recovery, Prioritäten, Ziel-Drops, Farm-Plan, Claim-Engine, Live-Inventar-Patches,
Reconciler und kleine Watch-Helfer. Was fehlt, ist der Teil, der heute in React-Hooks
steckt: Zustand, Timer, Reihenfolge der Effekte.

Update: Schritte 1 bis 5 sind umgesetzt (`state.rs`, `effects.rs`, `timers.rs`,
`inputs.rs`, `commands.rs`, `runtime.rs`). Die Live-Probe heißt `engine_probe`
(`DROPPILOT_LEGACY_DIR=%APPDATA%\droppilot cargo test engine_probe -- --ignored --nocapture`,
Auto-Claim nur mit `DROPPILOT_PROBE_CLAIM=1`, Laufzeit über `DROPPILOT_PROBE_SECS`).
Sie ist auf Windows noch nicht gelaufen. Bekannte Abweichung: `drop_progress` liefert
`Option`, also zählen „keine Antwort“ und „keine Sitzung“ beide als „keine Bestätigung“.

## Idee: React-Semantik nachbauen, nicht neu erfinden

In `useAppModel` hängt alles über Memos und Effekte zusammen. Jede Zustandsänderung
löst ein Re-Render aus: abgeleitete Werte werden neu berechnet, dann laufen die Effekte
in fester Reihenfolge, die wieder Zustand ändern können. Der Loop macht genau das:

1. **`EngineState`** (ein Struct, gehört genau einer tokio-Task): Einstellungen, Auth,
   Inventar (`InventoryState`, `fetched_at`, Anker, Kampagnen), `watching`,
   Suppression-State, `active_target_game`, `auto_select_enabled`, Cooldowns,
   manueller Override und Pick, Kanal-Store (Liste, Spiel, loading/refreshing, Diff),
   Stall-Tracker, Probe, No-farmable-Marker, Watch-Stats (`last_ok`, `last_error`,
   `next_at`), Prioritäts-Listen-Key, Sticky-Drop-Id, `ClaimEngine`, `PubSubReconciler`.
2. **`derive(&state, now) -> Derived`**: rein, entspricht den `useMemo`s. Orchestrierungs-
   Kategorien, Prioritäten-Reihenfolge, bestes Spiel, sichtbares und angezeigtes Ziel,
   Ziel-Drops mit aktivem Drop, Kanal-Allowlist, `can_auto_select`.
3. **`settle(&mut state, now) -> Vec<Io>`**: entspricht einem Render-Zyklus. Berechnet
   `Derived`, führt die Effekte in der Reihenfolge von `useAppModel` aus und wiederholt das,
   bis sich nichts mehr ändert (Obergrenze 8 Runden, sonst Warn-Log, wie eine
   Render-Schleife in React). Effekte ändern nur `state` und sammeln `Io`-Aufträge.
4. **`Io`** (Netzwerk, läuft außerhalb des Zustands): Inventar holen, Kanäle holen,
   Watch-Ping, Drop-Progress-Poll, Claim, Tracker abonnieren. Ergebnisse kommen als
   `Input` zurück in die Task.
5. **Timer**: kein `setTimeout`-Geflecht. `next_wake(&state) -> Option<i64>` ist das
   Minimum aller Fristen (Ping `next_at`, Inventar-Refresh, Suppression-Hold-Ende,
   nächstes Cooldown-Ende, Reconciler-Deadline, Claim-Probe, Drop-Progress-Poll). Die
   Task schläft mit `tokio::select!` bis dahin oder bis ein `Input`/`Command` kommt.
6. **UI**: nach jedem `settle` ein `Snapshot` (serde, camelCase, gleiche Feldnamen wie
   heute im Renderer) per `emit`. Befehle der UI (`Command`: Start/Stop, Kanal wählen,
   Autopilot an/aus, Einstellungen, Claim now) kommen per `invoke`.

So bleibt jede Entscheidung testbar: `settle` ist synchron und deterministisch
(`now` wird übergeben). Szenario-Tests füttern `Input`s und prüfen `Io` und `Snapshot`.

## Effekt-Reihenfolge (aus `useAppModel`)

1. Inventar-Refresh-Plan (`useInventoryRefresh`): Frist je Modus (watching/idle).
2. Watch-Ping-Plan (`useWatchPing`): Frist `next_at`, Neustart nur bei neuem `watch_ping_key`.
3. Drop-Progress-Poll (`useDropProgressPoll`): Grundabfrage bei Watch-Start, dann nur wenn veraltet.
4. Prioritäten (`usePriorityOrchestration`): Plan bei Inventar „ready“, Stop wenn kein Spiel
   mehr geht, nächstes Ziel, Listen-Key nachziehen.
5. Suppression-Sync (`useWatchSuppressionSync`): Safety-Clear oder `sync`-Event, Hold-Frist.
6. Kanäle (`useChannels`): Fetch für das angezeigte Ziel, Tracker-Diffs, Autopilot
   (Auto-Select, Auto-Switch, Clear).
7. Claim-Probe (`useClaimProbe`) und Stall Recovery (`useStallRecovery`).
8. Auto-Claim nach jedem Inventar-Fetch, PubSub-Patches mit Reconciler.

Alerts, Activity-Feed, Debug-Snapshots und Demo-Modus bleiben vorerst im Renderer
(Phase 4 entscheidet, was davon ins Backend wandert).

## Schritte (je ein Commit, jeweils `cargo test` + `clippy` grün)

1. `engine/state.rs`: `EngineState`, `Derived`, `derive()` mit Tests gegen die bekannten
   TS-Szenarien (Ziel, Anzeige-Ziel, Allowlist).
2. `engine/effects.rs`: `settle()` mit den Effekten 4 und 5 (Prioritäten, Suppression),
   dann 6 (Kanäle und Autopilot), dann 7 (Stall, Probe). Szenario-Tests:
   manueller Stop hält 2 min, Stall-Stop retargetet, Listen-Edit preemptet.
3. `engine/timers.rs`: `next_wake()` und Frist-Buchhaltung für Ping, Refresh, Poll.
4. `engine/runtime.rs`: tokio-Task mit `Input`/`Command`/`Io`, verdrahtet mit
   `TwitchService`, `ChannelTracker`, `UserPubSub`. Noch nicht beim App-Start aktiv.
5. Live-Probe erweitern: Engine 10 Minuten headless laufen lassen und Log mit der
   Electron-App vergleichen (Windows-Testliste).

## Risiken

- Reihenfolge-Unterschiede zu React (Effekte sehen dort teils alte Werte aus dem
  gleichen Render). Gegenmittel: die bekannten Race-Tests aus TS als Szenarien
  übernehmen und auf Windows parallel zur Electron-App vergleichen.
- Zufalls-Jitter (Ping, Refresh) wird injizierbar, damit Tests deterministisch bleiben.
