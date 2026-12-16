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

## Offen

1. **Signaturschlüssel für `tauri-plugin-updater`:** `npx tauri signer generate`
   erzeugt ein Schlüsselpaar. Der private Schlüssel muss als GitHub-Secret
   (`TAURI_SIGNING_PRIVATE_KEY` + Passwort) hinterlegt werden, der öffentliche
   kommt in `tauri.conf.json`. Das kann nur der Repo-Besitzer.
2. **Brücken-Release:** Der Tag-Build muss den Tauri-Installer in `latest.yml`
   eintragen (Dateiname, `sha512` als Base64, Größe), damit electron-updater ihn
   lädt und mit `/S` startet. Danach liest die Tauri-App ihr eigenes `latest.json`.
3. **Autostart:** `tauri-plugin-autostart` mit dem alten `autoStart`-Wert. Der alte
   Electron-Run-Eintrag muss dabei verschwinden.
4. **Benachrichtigungen und Webhooks bei geschlossenem Fenster** (heute im Renderer).
5. **Update-Verlauf in der App** (`app/releaseHistory`) in Rust.
6. Erst danach: Preview-Release (Phase 6).
