; Tauri's uninstaller knows a Run value by the app's name; Lootnap's has the identifier (src/autostart.rs).
; A newer installer runs the old uninstaller first, unless told not to, and does not say so. But then it runs in its own
; folder, and otherwise from a copy elsewhere. Start at login has to outlast that.
; shortcut: "Uninstall" in the installer of the same version runs there too and leaves the value, which then starts nothing.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
  ${AndIf} $EXEDIR != $INSTDIR
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${BUNDLEID}"
  ${EndIf}
!macroend

; What an update left of the version before (src/update/windows.rs), if Lootnap was not started since.
!macro NSIS_HOOK_PREUNINSTALL
  Delete "$INSTDIR\lootnap-old.exe"
  Delete "$INSTDIR\lootnap-copy.exe"
  Delete "$INSTDIR\fgcd-old.exe"
  Delete "$INSTDIR\fgcd-copy.exe"
!macroend

; Up to 0.1.1 Lootnap was called Free Game Claimer Desktop, and its update runs this installer in its own folder. What Windows
; knows of it there gets the new name (src/old_name.rs does the rest). Tauri makes no shortcuts during an update.
!define OLDNAME "Free Game Claimer Desktop"

!macro RENAME_OLD_SHORTCUT FOLDER
  ${If} ${FileExists} "${FOLDER}\${OLDNAME}.lnk"
    Delete "${FOLDER}\${OLDNAME}.lnk"
    CreateShortcut "${FOLDER}\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    !insertmacro SetLnkAppUserModelId "${FOLDER}\${PRODUCTNAME}.lnk"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ReadRegStr $R0 SHCTX "${WINDOWSUNINSTKEY}\${OLDNAME}" "InstallLocation"
  ${If} $R0 == '"$INSTDIR"'
    !insertmacro RENAME_OLD_SHORTCUT "$SMPROGRAMS"
    !insertmacro RENAME_OLD_SHORTCUT "$DESKTOP"
    DeleteRegKey SHCTX "${WINDOWSUNINSTKEY}\${OLDNAME}"
    DeleteRegKey SHCTX "${MANUKEY}\${OLDNAME}"
  ${EndIf}
!macroend
