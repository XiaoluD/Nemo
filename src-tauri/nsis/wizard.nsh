; Nemo brand installer wizard (prototype C, "brand immersive").
;
; The UI is drawn by the NemoWiz plugin (nsis/wizard/nemowiz.c, 32-bit DLL) in
; an overlay window that covers the stock NSIS wizard frame:
;   C1 welcome  ->  C2 install location + options  ->  C3 installing  ->  C4 done
;
; installer.nsi declares three pages that use the functions below:
;   Page custom NemoWizardPage      ; C1 + C2, starts the install
;   Page instfiles                  ; stock page, hidden, runs Section Install
;   Page custom NemoFinishPage      ; C4
;
; Install scope (C2): "仅我使用" (per user, no elevation, %LOCALAPPDATA%\小丑鱼)
; or "本机所有用户" (machine wide, C:\Program Files\NemoTV, HKLM, all-user
; shortcuts).  The manifest stays asInvoker: the wizard picks the scope, and
; for "all users" it starts an elevated copy of setup.exe with /ALLUSERS (the
; UAC prompt) and exits; that child skips C1/C2 (AllUsersArg branch below).
;
; Keep this file ASCII-only: the plugin renders all localised text itself.
; Language: the wizard defaults to Simplified Chinese (forced below, whatever
; the system UI language is); every page carries a [Chinese][English] switch
; and GetLang reports the final choice so $LANGUAGE can be synced with it.

; Choices reported by the wizard. .onInit presets them for silent / passive
; installs where the wizard pages are skipped.
Var WizResult
Var WizDir
Var WizDesktop
Var WizStartMenu
Var WizRun
Var WizPrevVersion
Var WizVersionKind
Var WizLang
Var WizMode
Var NemoDirWritable
Var NemoAllPrevVer
Var NemoAllDir

; NemoWiz::Page1 arguments: existingVersion appVersion installDir estimatedKB
; language versionKind defaultDir sharedDir mode
; defaultDir = per-user default folder; sharedDir = all-users default folder;
; mode = user | all | child (see Page1 in nemowiz.c).
!macro NemoWizPage1 _mode
  NemoWiz::Page1 "$WizPrevVersion" "${VERSION}" "$INSTDIR" "${ESTIMATEDSIZE}" "$LANGUAGE" "$WizVersionKind" "$LOCALAPPDATA\${PRODUCTNAME}" "$PROGRAMFILES64\NemoTV" "${_mode}"
!macroend

; C1 welcome -> C2 location / options. Blocks inside the plugin until the user
; clicks "Install", "Cancel" or closes the window.
Function NemoWizardPage
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    Abort
  ${EndIf}

  ; Elevated /ALLUSERS child (the "all users" choice was made in the parent
  ; wizard): folder, shortcut toggles and language travel as /D=, /O= and /L=
  ; (see .onInit).  Skip C1/C2, attach the overlay to C3 and install.
  ${If} $AllUsersArg = 1
    StrCpy $WizVersionKind "new"
    StrCpy $WizPrevVersion ""
    StrCpy $WizDesktop "1"
    StrCpy $WizStartMenu "1"
    StrCpy $WizRun "1"
    ${If} $AllUsersOpt != ""
      StrCpy $WizDesktop $AllUsersOpt 1 0
      StrCpy $WizStartMenu $AllUsersOpt 1 1
      StrCpy $WizRun $AllUsersOpt 1 2
    ${EndIf}
    NemoWiz::SetOptions "$WizDesktop" "$WizStartMenu" "$WizRun"
    !insertmacro NemoWizPage1 "child"
    Pop $WizResult
    StrCpy $WizDir "$INSTDIR"
    ; Switch the overlay to C3 before NSIS creates the hidden instfiles page.
    NemoWiz::EnterInstall
    Return
  ${EndIf}

  ; Classify the existing installation so C1 can word its tagline.  An install
  ; for all users lives in HKLM (InstallMode=all, written by the elevated
  ; child); a per-user install lives in HKCU.  Prefer the all-users one.
  ClearErrors
  ReadRegStr $WizPrevVersion SHCTX "${UNINSTKEY}" "DisplayVersion"
  StrCpy $WizMode "user"
  StrCpy $NemoAllDir ""
  ReadRegStr $0 HKLM "${UNINSTKEY}" "InstallMode"
  ${If} $0 == "all"
    StrCpy $WizMode "all"
    ReadRegStr $NemoAllPrevVer HKLM "${UNINSTKEY}" "DisplayVersion"
    ReadRegStr $1 HKLM "${UNINSTKEY}" "UninstallString"
    ${If} $1 != ""
      StrCpy $1 $1 -1 1
      ${GetParent} $1 $NemoAllDir
    ${EndIf}
    StrCpy $WizPrevVersion $NemoAllPrevVer
  ${EndIf}
  ${If} $WizPrevVersion == ""
    StrCpy $WizVersionKind "new"
  ${Else}
    nsis_tauri_utils::SemverCompare "${VERSION}" $WizPrevVersion
    Pop $VersionCompareResult
    ${If} $VersionCompareResult = 1
      StrCpy $WizVersionKind "upgrade"
    ${ElseIf} $VersionCompareResult = -1
      StrCpy $WizVersionKind "downgrade"
    ${Else}
      StrCpy $WizVersionKind "same"
    ${EndIf}
  ${EndIf}

  ${If} $WizMode == "all"
    ; Existing all-users install: start on "all users" + its folder.
    ${If} $NemoAllDir != ""
    ${AndIf} $CmdLineInstallDir == ""
      StrCpy $INSTDIR $NemoAllDir
    ${EndIf}
  ${Else}
    ; The installer runs as the current user.  If the recorded install folder
    ; (e.g. C:\Program Files\... from an older or manual pick) is not writable
    ; for this account, fall back to the per-user default and treat the run as a
    ; fresh install; otherwise every File would pop NSIS's stock Abort/Retry/
    ; Ignore error box and the install would end up "succeeding" with 0 files.
    NemoWiz::DirWritable "$INSTDIR"
    Pop $NemoDirWritable
    ${If} $NemoDirWritable != "1"
      StrCpy $INSTDIR "$LOCALAPPDATA\${PRODUCTNAME}"
      StrCpy $WizPrevVersion ""
      StrCpy $WizVersionKind "new"
    ${EndIf}
  ${EndIf}

  ; Prefer Simplified Chinese by default, regardless of the system UI language.
  ; The plugin shows a [Chinese][English] switch on every page to flip it.
  StrCpy $LANGUAGE 2052

  ; existingVersion appVersion installDir estimatedKB language versionKind
  ; defaultDir sharedDir mode
  !insertmacro NemoWizPage1 "$WizMode"
  Pop $WizResult
  ${If} $WizResult != "install"
    ; "Cancel" on C1 (or the window was closed): leave without installing.
    Quit
  ${EndIf}

  ; Mirror the language chosen in the wizard into NSIS's own (hidden) pages so
  ; stock strings and error messages match the overlay.
  NemoWiz::GetLang
  Pop $WizLang
  ${If} $WizLang != ""
    StrCpy $LANGUAGE $WizLang
  ${EndIf}

  NemoWiz::GetDir
  Pop $WizDir
  ${If} $WizDir != ""
    StrCpy $INSTDIR $WizDir
  ${EndIf}

  NemoWiz::GetOption "desktop"
  Pop $WizDesktop
  ${If} $WizDesktop == ""
    StrCpy $WizDesktop 1
  ${EndIf}

  NemoWiz::GetOption "startmenu"
  Pop $WizStartMenu
  ${If} $WizStartMenu == ""
    StrCpy $WizStartMenu 1
  ${EndIf}

  NemoWiz::GetOption "run"
  Pop $WizRun
  ${If} $WizRun == ""
    StrCpy $WizRun 1
  ${EndIf}

  NemoWiz::GetMode
  Pop $WizMode
  ${If} $WizMode == "all"
    ; "All users on this PC": hand over to an elevated copy of setup.exe and
    ; step aside.  /ALLUSERS -> skip C1/C2 and install to HKLM + Program Files
    ; + all-user shortcuts; /L= language, /O= desktop|start-menu|launch;
    ; /D= must stay last and unquoted (NSIS rule, spaces in the path are fine).
    StrCpy $0 "/ALLUSERS /L=$WizLang /O=$WizDesktop$WizStartMenu$WizRun /D=$INSTDIR"
    NemoWiz::RunElevated "$EXEPATH" "$0"
    Pop $1
    ${If} $1 != "1"
      NemoWiz::Info "needadmin"
    ${EndIf}
    Quit
  ${EndIf}

  ; "Only me" over an existing all-users install: that copy lives in Program
  ; Files + HKLM and only an elevated uninstaller can remove it.  Run it first
  ; (one UAC prompt; it cleans up asynchronously); if declined, stop before
  ; touching anything.
  ReadRegStr $0 HKLM "${UNINSTKEY}" "InstallMode"
  ${If} $0 == "all"
    ReadRegStr $1 HKLM "${UNINSTKEY}" "UninstallString"
    StrCpy $NemoAllDir ""
    ${If} $1 != ""
      StrCpy $1 $1 -1 1
      ${GetParent} $1 $NemoAllDir
    ${EndIf}
    ${If} $NemoAllDir != ""
    ${AndIf} $NemoAllDir != $INSTDIR
    ${AndIf} ${FileExists} "$NemoAllDir\uninstall.exe"
      NemoWiz::RunElevatedWait "$NemoAllDir\uninstall.exe" "/S"
      Pop $1
      ${If} $1 == "0"
        NemoWiz::Info "needadmin_remove"
        Quit
      ${EndIf}
    ${EndIf}
  ${EndIf}

  ; Switch the overlay to C3 before NSIS creates the hidden instfiles page.
  NemoWiz::EnterInstall
FunctionEnd

; C4 done. "Launch" starts the app right away; either choice closes the wizard.
Function NemoFinishPage
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    Abort
  ${EndIf}

  NemoWiz::Done
  Pop $WizResult
  ${If} $WizResult == "launch"
    Call RunMainBinary
  ${EndIf}
FunctionEnd
