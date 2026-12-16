; NSIS hooks for the Tauri installer (bundle > windows > nsis > installerHooks).
; Bridge from the Electron app: after installing, remove the old Electron
; install silently so there is one Start menu entry and one autostart.
; electron-builder registers its per-user uninstaller under the app GUID,
; UUID v5 of the appId "com.droppilot.app" in electron-builder's namespace
; (50e065bc-3134-11e6-9bab-38c9862bdaf3). Its user data in %APPDATA%\droppilot
; stays (deleteAppDataOnUninstall is off); the Tauri app imports it on first start.

!define DP_ELECTRON_UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\ff640871-064b-5b66-8d32-83e330f63f5e"

!macro NSIS_HOOK_POSTINSTALL
  ReadRegStr $0 HKCU "${DP_ELECTRON_UNINSTALL_KEY}" "QuietUninstallString"
  StrCmp $0 "" dp_no_electron
    DetailPrint "Removing the old DropPilot (Electron) install"
    ExecWait $0 $1
    DetailPrint "Old DropPilot uninstaller exit code: $1"
  dp_no_electron:
!macroend
