; NSIS hooks for the Tauri installer (bundle > windows > nsis > installerHooks).
; They make the update from the Electron app to this one look like any other update.

; --- Started by the Electron app's updater -----------------------------------
; electron-updater runs the installer with `--updated` (plus `/S` when it installs
; on quit, and `--force-run` after "restart now"). Tauri's installer does not know
; these and would show its full wizard. Translate them where the installer reads
; its command line: `/P` = progress window only, `/R` = start the app afterwards.
; Tauri's own updater never passes `--updated`.
Var DpFound

!macro DP_GetParameters RESULT
  !insertmacro GetParametersCall ${RESULT}
  !ifndef __UNINSTALL__
    ${StrLoc} $DpFound "${RESULT}" "--updated" ">"
    ${If} $DpFound != ""
      ${StrLoc} $DpFound "${RESULT}" "--force-run" ">"
      StrCpy ${RESULT} "${RESULT} /P"
      ${If} $DpFound != ""
        StrCpy ${RESULT} "${RESULT} /R"
      ${EndIf}
    ${EndIf}
  !endif
!macroend
!undef GetParameters
!define GetParameters "!insertmacro DP_GetParameters"

; --- Remove the Electron install ---------------------------------------------
; electron-builder registers its per-user uninstaller under the app GUID,
; UUID v5 of the appId "com.droppilot.app" in electron-builder's namespace
; (50e065bc-3134-11e6-9bab-38c9862bdaf3). Its user data in %APPDATA%\droppilot
; stays (deleteAppDataOnUninstall is off); the Tauri app imports it on first start.
!ifndef DP_ELECTRON_GUID
  !define DP_ELECTRON_GUID "ff640871-064b-5b66-8d32-83e330f63f5e"
!endif
!define DP_RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define DP_ELECTRON_UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${DP_ELECTRON_GUID}"

; Before our files and shortcuts are written: both apps call their shortcuts
; "DropPilot", so the old uninstaller would delete ours.
!macro NSIS_HOOK_PREINSTALL
  Push $0
  Push $1
  Push $2
  ; "C:\...\Uninstall DropPilot.exe" /currentuser
  ReadRegStr $0 HKCU "${DP_ELECTRON_UNINSTALL_KEY}" "UninstallString"
  ${If} $0 != ""
    StrCpy $0 $0 "" 1
    ${StrLoc} $1 $0 '"' ">"
    StrCpy $0 $0 $1
    ${GetParent} $0 $1
    ${If} ${FileExists} "$0"
      DetailPrint "Removing the old DropPilot (Electron) install"
      ; `_?=` keeps the uninstaller in place, so ExecWait really waits for it.
      ExecWait '"$0" /currentuser /S _?=$1' $2
      DetailPrint "Old DropPilot uninstaller exit code: $2"
      ${If} $2 = 0
        ; With `_?=` it cannot delete itself.
        Delete "$0"
        RMDir "$1"
      ${EndIf}
    ${EndIf}
    ; "Start with Windows" still names the old exe. The app corrects that when it
    ; runs, but after an install on quit the next start may be Windows itself.
    ReadRegStr $2 HKCU "${DP_RUN_KEY}" "com.droppilot.app"
    ${If} $2 != ""
      WriteRegStr HKCU "${DP_RUN_KEY}" "com.droppilot.app" '"$INSTDIR\${MAINBINARYNAME}.exe" --hidden'
    ${EndIf}
  ${EndIf}
  Pop $2
  Pop $1
  Pop $0
!macroend

; --- Refresh icons after an install or update --------------------------------
; Windows keeps icons in a cache keyed by the exe's path. An update keeps the
; path, so without this the taskbar, Start menu and shortcuts can go on showing
; the previous version's icon. SHCNE_ASSOCCHANGED (0x08000000) with
; SHCNF_IDLIST (0) tells the shell to drop its cached icons and reload them.
!macro NSIS_HOOK_POSTINSTALL
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
