# DropPilot auf Tauri + Rust umbauen

Stand: 2026-12-16 · Branch `claude/project-thread-kg1rep`

## Warum

Gemessen an v4.2.2 nach 17 Stunden Laufzeit (vermutlich im Tray):

| Prozess  | RAM    |
| -------- | ------ |
| main     | 112 MB |
| renderer | 146 MB |
| gpu      | 75 MB  |
| utility  | 52 MB  |
| **Summe** | **~385 MB** |

Die CPU-Last ist praktisch null (im Schnitt unter 0,3 % eines Kerns). Das Problem ist also der Arbeitsspeicher.

Die Ursache liegt in der Architektur: Die gesamte Steuerlogik liegt im React-Renderer. Gemeint sind Watch Engine, Auto-Switch, Stall Recovery, Prioritäten-Orchestrierung, Claim Engine und Inventar-Refresh (`src/renderer/shared/hooks/{watch,inventory,priority}`, `shared/domain`, `useAppModel.ts`). Deshalb muss ein kompletter Chromium-Renderer auch dann laufen, wenn das Fenster im Tray versteckt ist.

## Ziel

- Im Tray läuft nur ein Rust-Prozess ohne Webview. Ziel: unter 40 MB.
- Mit offenem Fenster sind es Rust plus WebView2. Ziel: deutlich unter dem heutigen Stand.
- Gleiches Verhalten wie v4.x: dieselben Einstellungen, dieselbe Oberfläche, dieselben Update-Kanäle (stable/preview).
- Bestehende Nutzer werden automatisch und ohne Handarbeit migriert. Login, Einstellungen und Statistik bleiben erhalten.

## Architektur

```
src-tauri/            Rust: der einzige Prozess, der immer läuft
  storage/            settings/session/stats als JSON (gleiches Format wie heute)
  twitch/             client (GQL, integrity, cookies), service, user_pubsub, tracker, watch ping
  engine/             watch engine, stall recovery, priority, claim engine (Port der reinen TS-Funktionen)
  app/                tray, fenster, notifications, autostart, updater, migration
src/renderer/         React-UI, bleibt weitgehend gleich, wird zur reinen Anzeige
```

- **Die Engine läuft im Backend.** Die heutigen reinen Funktionen (`watchEngine.ts`, `watchStallRecovery.ts`, `channelEngine.ts`, `retargetPolicy.ts`, `gameCooldowns.ts`, `inventoryClaimEngine.ts`, `farmPlan.ts`, `dropDomain.ts` usw.) werden 1:1 nach Rust portiert, ihre Vitest-Tests als Rust-Tests gleich mit. Die Logik, die heute in den React-Hooks verdrahtet ist, also Timer und Reihenfolge, wird ein Rust-Loop (tokio). Vor diesem Schritt werden `docs/watch-engine.md` und `watch-flow.puml` gelesen.
- **Die UI ist nur Ansicht.** Das Backend sendet einen Zustands-Snapshot plus Events (`emit`), die UI schickt Befehle (`invoke`). `window.electronAPI` wird durch einen Adapter mit gleicher Form ersetzt (`src/renderer/shared/utils/ipc.ts`). Dadurch ändern sich die Feature-Komponenten kaum.
- **Tray:** Beim Schließen in den Tray wird das Webview-Fenster zerstört und nicht nur versteckt. Beim Öffnen aus dem Tray wird es neu erzeugt und holt sich den Snapshot.
- **Login:** Wie heute läuft der Device-Code-Flow in einem Tauri-Fenster auf twitch.tv/activate. Danach werden die twitch.tv-Cookies aus dem Webview gelesen. Das ist ein Risiko und wird in Phase 0 geprüft.
- **Netzwerk:** `reqwest` (rustls) und `tokio-tungstenite` für PubSub und Tracker. Die UI macht weiterhin keine Netzwerkaufrufe.

## Update und Umstieg von Electron

1. **Brücken-Release:** Die neue Version wird als NSIS-Installer zusätzlich in der `latest.yml` (bzw. `preview.yml`) veröffentlicht, die electron-updater liest. Die alte App lädt ihn herunter und führt ihn still aus (`/S`). Für den Nutzer ist das ein ganz normales Update.
2. **Altes entfernen:** Ein NSIS-Installer-Hook (`bundle > windows > nsis > installerHooks`) findet die alte Electron-Installation (Per-User-NSIS, `com.droppilot.app`), beendet sie und deinstalliert sie still. Damit gibt es keine zwei Einträge im Startmenü oder Autostart.
3. **Daten übernehmen:** Beim ersten Start liest die Tauri-App `%APPDATA%\DropPilot\{settings,session,stats}.json` (Klartext-JSON, nicht verschlüsselt) und kopiert sie in ihr eigenes Datenverzeichnis. Die alten Dateien bleiben als Backup liegen.
4. **Danach:** `tauri-plugin-updater` mit signierten Updates über GitHub Releases, ein `latest.json` je Kanal (stable/preview). `scripts/changelog/*` und das Release-Body-Format für den In-App-Verlauf bleiben gleich.
5. **Autostart** wird über `tauri-plugin-autostart` mit dem alten Wert aus settings.json neu gesetzt.

## Phasen (jeweils eigener PR)

0. **Spike:** Tauri-Gerüst, Tray, Fenster zerstören und wiederherstellen, Login-Fenster mit Cookie-Auslesen, RAM messen. Abbruchkriterium: Wenn Cookies nicht lesbar sind oder der RAM im Tray über 60 MB liegt, wird neu bewertet.
1. **Speicher und Migration:** settings/session/stats in Rust, Import aus `%APPDATA%\DropPilot`.
2. **Twitch-Schicht:** client, service, user PubSub, tracker, watch ping. Parität wird per Vergleich der GQL-Antworten gegen die Electron-Version geprüft.
3. **Engine-Port:** reine Funktionen und Tests portieren, danach den Orchestrierungs-Loop.
4. **UI-Anbindung:** IPC-Adapter, Snapshot und Events, Hooks werden zu dünnen Anzeige-Hooks.
5. **Updater und Brücken-Release:** NSIS-Hooks, Signaturschlüssel, CI (`build.yml`) für Rust und Tauri.
6. **Preview-Test:** Brücken-Release zuerst auf dem preview-Kanal, auf der eigenen Maschine von v4.2.x aus aktualisieren, Daten und Login prüfen. Danach stable.

Bis Phase 6 bleibt die Electron-App auf `main` unverändert und auslieferbar.

## Offene Risiken

- Cookie-Zugriff im Tauri-Webview (Phase 0).
- Twitch-Integrity- und Client-Header verhalten sich mit reqwest eventuell anders als mit Node fetch.
- macOS: Heute gibt es dort kein Auto-Update. Der Build läuft weiter, die Migration ist nur für Windows nötig.
- Code-Signing: Ist der Electron-Installer nicht signiert, prüft electron-updater keine Publisher-Signatur. Das wird in Phase 5 geprüft.
