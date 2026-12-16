# Plan: Updater und Umstieg von Electron (Phase 5)

Spec: `docs/superpowers/specs/2026-12-16-tauri-rewrite-design.md`, Abschnitt
„Update und Umstieg von Electron“.

## Erledigt

- **Daten übernehmen:** Release-Builds importieren beim ersten Start
  `%APPDATA%\droppilot\{settings,session,stats}.json` (Marker-Datei, nur einmal,
  nichts wird überschrieben). Dev-Builds nur mit `DROPPILOT_IMPORT_LEGACY=1`.
- **Altes entfernen:** `src-tauri/windows/hooks.nsh` (`NSIS_HOOK_POSTINSTALL`) liest
  `QuietUninstallString` unter
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ff640871-064b-5b66-8d32-83e330f63f5e`
  (electron-builder-GUID = UUID v5 von `com.droppilot.app` im
  electron-builder-Namespace) und führt ihn aus. Die Nutzerdaten bleiben liegen.
- **CI:** `.github/workflows/tauri.yml` prüft `cargo fmt`, `clippy -D warnings` und
  `cargo test` bei PRs. Auf `claude/**`-Branches und per Hand baut es zusätzlich den
  Windows-Installer als Artefakt (nicht signiert, nicht veröffentlicht).

- **Updater:** `src-tauri/src/app/updates.rs` liest je Kanal das neueste GitHub-Release
  mit `latest.json`. Der Signaturschlüssel liegt als Secret `TAURI_SIGNING_PRIVATE_KEY`
  im Repo, der öffentliche Teil in `tauri.conf.json`.
- **Autostart, Benachrichtigungen, Webhook, Update-Verlauf** laufen in Rust.
- **Release-Ablauf:** `build.yml` packt für Windows die Tauri-App. `scripts/tauri/collect.mjs`
  legt Installer, `latest.yml` (für installierte Electron-Apps) und `latest.json` in
  `release/`. macOS bekommt weiter die Electron-App als `.dmg`.
- **Start durch electron-updater:** Es ruft den Installer mit `--updated` auf (mit
  `--force-run` bei „Jetzt neu starten“, mit `/S` beim Beenden). `hooks.nsh` übersetzt das in
  Tauris `/P` und `/R`, sonst erschiene der ganze Assistent.
- **Reihenfolge:** Der Electron-Uninstaller läuft vor dem Kopieren. Danach würde er die neuen
  Verknüpfungen löschen, weil sie genauso heißen. Auch der Autostart-Eintrag wird dort
  umgestellt.
- **Geprobt** am 2026-12-16 auf Windows 11 mit getrennten Test-Produkten (eigene App-Id,
  eigener Datenordner): „Jetzt neu starten“ und „Später“, jeweils mit Datenübernahme,
  Verknüpfungen, Autostart und entfernter alter App.

## Offen

1. PR nach `main`. Ab dem Merge liefert jedes Windows-Release die Tauri-App aus.
2. Release Candidate für den Kanal `preview`, auf einem echten Rechner prüfen.
3. Stabiles Release.
