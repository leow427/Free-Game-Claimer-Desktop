; Tauri's uninstaller knows a Run value by the app's name; FGCD's has the identifier (src/autostart.rs).
; A newer installer runs the old uninstaller first, unless told not to, and does not say so. But then it runs in its own
; folder, and otherwise from a copy elsewhere. Start at login has to outlast that.
; shortcut: "Uninstall" in the installer of the same version runs there too and leaves the value, which then starts nothing.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $EXEDIR != $INSTDIR
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${BUNDLEID}"
  ${EndIf}
!macroend

; What an update left of the version before (src/update/windows.rs), if FGCD was not started since.
!macro NSIS_HOOK_PREUNINSTALL
  Delete "$INSTDIR\fgcd-old.exe"
  Delete "$INSTDIR\fgcd-copy.exe"
!macroend
