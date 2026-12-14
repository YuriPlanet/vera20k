; NSIS installer hooks for migrating legacy VERA20k desktop launcher installs
; ("VERA 20000 LAUNCHER" and "VERA 20 000 LAUNCHER") cleanly into
; "VERA20K Launcher" without touching shared user data under ${BUNDLEID}.
;
; Included by Tauri's installer.nsi before PRODUCTNAME / process.nsh /
; shell.nsh are defined; macros expand inside Section Install where all Tauri
; defines and helpers (CheckIfAppIsRunning, IsShortcutTarget, UnpinShortcut,
; SetLnkAppUserModelId) are in scope.

Var LegacyIdx
Var LegacyName
Var LegacyDir
Var LegacyChar
Var LegacyMigrated
Var LegacyHadDesktop
Var LegacyShortcutMatch

!macro NSIS_HOOK_PREINSTALL
  StrCpy $LegacyMigrated 0
  StrCpy $LegacyHadDesktop 0
  StrCpy $LegacyIdx 0

  ${DoWhile} $LegacyIdx < 2
    ${If} $LegacyIdx = 0
      StrCpy $LegacyName "VERA 20000 LAUNCHER"
    ${Else}
      StrCpy $LegacyName "VERA 20 000 LAUNCHER"
    ${EndIf}

    ReadRegStr $LegacyDir SHCTX "${MANUKEY}\$LegacyName" ""
    ${If} $LegacyDir == ""
      ReadRegStr $LegacyDir SHCTX "${WINDOWSUNINSTKEY}\$LegacyName" "InstallLocation"
    ${EndIf}

    ; Normalize optional surrounding quotes and trailing backslash.
    ${If} $LegacyDir != ""
      StrCpy $LegacyChar $LegacyDir 1
      ${If} $LegacyChar == "$\""
        StrCpy $LegacyDir $LegacyDir "" 1
      ${EndIf}
      StrCpy $LegacyChar $LegacyDir 1 -1
      ${If} $LegacyChar == "$\""
        StrCpy $LegacyDir $LegacyDir -1
      ${EndIf}
      StrCpy $LegacyChar $LegacyDir 1 -1
      ${If} $LegacyChar == "\"
        StrCpy $LegacyDir $LegacyDir -1
      ${EndIf}
    ${EndIf}

    ${If} $LegacyDir != ""
    ${AndIf} ${FileExists} "$LegacyDir\${MAINBINARYNAME}.exe"
      StrCpy $LegacyMigrated 1

      ; Stop the running legacy launcher (if still open) before removing it.
      ${If} $LegacyDir != $INSTDIR
        !insertmacro CheckIfAppIsRunning "$LegacyDir\${MAINBINARYNAME}.exe" "$LegacyName"
      ${EndIf}

      ; Remove only shortcuts that actually target the legacy launcher binary.
      ${If} ${FileExists} "$SMPROGRAMS\$LegacyName.lnk"
        !insertmacro IsShortcutTarget "$SMPROGRAMS\$LegacyName.lnk" "$LegacyDir\${MAINBINARYNAME}.exe"
        Pop $LegacyShortcutMatch
        ${If} $LegacyShortcutMatch = 1
          !insertmacro UnpinShortcut "$SMPROGRAMS\$LegacyName.lnk"
          Delete "$SMPROGRAMS\$LegacyName.lnk"
        ${EndIf}
      ${EndIf}

      ${If} ${FileExists} "$DESKTOP\$LegacyName.lnk"
        !insertmacro IsShortcutTarget "$DESKTOP\$LegacyName.lnk" "$LegacyDir\${MAINBINARYNAME}.exe"
        Pop $LegacyShortcutMatch
        ${If} $LegacyShortcutMatch = 1
          StrCpy $LegacyHadDesktop 1
          !insertmacro UnpinShortcut "$DESKTOP\$LegacyName.lnk"
          Delete "$DESKTOP\$LegacyName.lnk"
        ${EndIf}
      ${EndIf}

      ; Remove only the known Tauri bundle files and empty legacy folder.
      ${If} $LegacyDir != $INSTDIR
        Delete "$LegacyDir\${MAINBINARYNAME}.exe"
        Delete "$LegacyDir\uninstall.exe"
        Delete "$LegacyDir\LICENSE-GPL"
        Delete "$LegacyDir\LEGAL.md"
        Delete "$LegacyDir\THIRD_PARTY_NOTICES.md"
        Delete "$LegacyDir\THIRD_PARTY_LICENSES.html"
        RMDir "$LegacyDir"
      ${EndIf}

      ; Remove legacy uninstall, install-location and autostart entries.
      ; Never delete $APPDATA\${BUNDLEID} or $LOCALAPPDATA\${BUNDLEID}.
      DeleteRegKey SHCTX "${WINDOWSUNINSTKEY}\$LegacyName"
      DeleteRegKey SHCTX "${MANUKEY}\$LegacyName"
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "$LegacyName"
    ${EndIf}

    IntOp $LegacyIdx $LegacyIdx + 1
  ${Loop}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; During /UPDATE, Tauri's CreateOrUpdate*Shortcut skips creating shortcuts
  ; for a renamed PRODUCTNAME. Recreate them when migrating from a legacy name.
  ${If} $LegacyMigrated = 1
  ${AndIf} $UpdateMode = 1
  ${AndIf} $NoShortcutMode <> 1
    ${IfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    ${EndIf}

    ${If} $LegacyHadDesktop = 1
    ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
      CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
    ${EndIf}
  ${EndIf}
!macroend
