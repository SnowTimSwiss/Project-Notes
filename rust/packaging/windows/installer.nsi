; Windows-Installer der Rust-Fassung. Er verhält sich wie der NSIS-Installer von electron-builder
; (assisted, oneClick: false), damit die Electron-Fassung per Update nahtlos hierher wechselt:
;
; - gleiche Registry-Schlüssel (GUID aus der appId), gleicher Ordner (%LOCALAPPDATA%\Programs\
;   project-notes bzw. Programme\project-notes), gleiches Programm (project-notes.exe)
; - versteht /S, --updated, --force-run (so ruft electron-updater und unser Updater ihn auf)
; - deinstalliert die vorhandene Version (auch die Electron-Fassung) mit deren Deinstallierer und
;   behält dabei Verknüpfungen und Benutzerdaten
; - legt resources\package-type = nsis ab, daran erkennt der Updater die Installationsart
;
; Bauen: makensis -DVERSION=27.0.0 -DBIN=pfad\project-notes.exe -DOUTDIR=pfad installer.nsi

Unicode true
SetCompressor /SOLID lzma
ManifestDPIAware true

!ifndef VERSION
  !error "VERSION fehlt (-DVERSION=...)"
!endif
!ifndef BIN
  !error "BIN fehlt (-DBIN=...\project-notes.exe)"
!endif
!ifndef OUTDIR
  !define OUTDIR "."
!endif
!ifndef LICENSE_FILE
  !define LICENSE_FILE "..\..\..\LICENSE"
!endif

!define PRODUCT_NAME "Project Notes"
!define PRODUCT_FILENAME "project-notes"
!define APP_EXE "project-notes.exe"
!define APP_GUID "c88addaa-909b-5b1f-8008-71a6c00d145e"
!define INSTALL_REGISTRY_KEY "Software\${APP_GUID}"
!define UNINSTALL_REGISTRY_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_GUID}"
!define UNINSTALLER "Uninstall ${PRODUCT_FILENAME}.exe"
!define PUBLISHER "Tim"
!define HOMEPAGE "https://github.com/SnowTimSwiss/Project-Notes"
!define FILE_CLASS "Project-Notes-Notizbuch"

Name "${PRODUCT_NAME}"
OutFile "${OUTDIR}\Project-Notes-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT_FILENAME}"
RequestExecutionLevel user
BrandingText "${PRODUCT_NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCT_NAME}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${PRODUCT_NAME} Setup"
VIAddVersionKey "LegalCopyright" "GPL-3.0-or-later"

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "WinMessages.nsh"

!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "${PRODUCT_NAME} starten"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "German"

Var updated
Var forceRun
Var perMachine

; Wo liegt eine vorhandene Installation? Pro Benutzer zuerst, dann für alle Benutzer.
Function .onInit
  ${GetParameters} $R0
  StrCpy $updated "0"
  StrCpy $forceRun "0"
  ClearErrors
  ${GetOptions} $R0 "--updated" $R1
  ${IfNot} ${Errors}
    StrCpy $updated "1"
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "--force-run" $R1
  ${IfNot} ${Errors}
    StrCpy $forceRun "1"
  ${EndIf}

  StrCpy $perMachine "0"
  SetShellVarContext current
  ReadRegStr $R2 HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation
  ${If} $R2 != ""
    StrCpy $INSTDIR $R2
    Return
  ${EndIf}
  ReadRegStr $R2 HKLM "${INSTALL_REGISTRY_KEY}" InstallLocation
  ${If} $R2 != ""
    ; Installation für alle Benutzer: das braucht Adminrechte. Ohne sie startet sich der
    ; Installer mit "runas" neu (eine UAC-Abfrage, wie bei electron-builder).
    UserInfo::GetAccountType
    Pop $R3
    ${If} $R3 != "Admin"
      ExecShell "runas" "$EXEPATH" "$R0"
      Quit
    ${EndIf}
    StrCpy $perMachine "1"
    SetShellVarContext all
    StrCpy $INSTDIR $R2
  ${EndIf}
FunctionEnd

; Die laufende App beenden (electron-updater und unser Updater beenden sie vorher selbst; das hier
; ist für den Fall, dass jemand den Installer von Hand startet).
!macro CLOSE_APP
  nsExec::Exec `"$SYSDIR\taskkill.exe" /IM "${APP_EXE}" /F`
  Pop $R9
  Sleep 300
!macroend

; SHCTX folgt SetShellVarContext: HKCU pro Benutzer, HKLM für alle Benutzer.

; Vorhandene Version entfernen, mit deren eigenem Deinstallierer. --updated behält die
; Benutzerdaten, --keep-shortcuts die Verknüpfungen (beides versteht auch electron-builder).
Function UninstallOld
  ReadRegStr $R0 SHCTX "${UNINSTALL_REGISTRY_KEY}" UninstallString
  ${If} $R0 == ""
    Return
  ${EndIf}
  ; '"C:\...\Uninstall project-notes.exe" /currentuser' → Pfad in Anführungszeichen herausholen
  StrCpy $R1 $R0 1
  ${If} $R1 == '"'
    StrCpy $R2 $R0 "" 1
    StrLen $R3 $R2
    StrCpy $R4 0
    loop:
      IntCmp $R4 $R3 done
      StrCpy $R5 $R2 1 $R4
      StrCmp $R5 '"' done
      IntOp $R4 $R4 + 1
      Goto loop
    done:
    StrCpy $R2 $R2 $R4
  ${Else}
    StrCpy $R2 $R0
  ${EndIf}
  ${IfNot} ${FileExists} $R2
    Return
  ${EndIf}
  ${If} $perMachine == "1"
    StrCpy $R6 "/allusers"
  ${Else}
    StrCpy $R6 "/currentuser"
  ${EndIf}
  InitPluginsDir
  CopyFiles /SILENT $R2 "$PLUGINSDIR\old-uninstaller.exe"
  ExecWait '"$PLUGINSDIR\old-uninstaller.exe" /S $R6 --keep-shortcuts --updated _?=$INSTDIR' $R7
  Delete $R2
FunctionEnd

Section "Install"
  !insertmacro CLOSE_APP
  Call UninstallOld

  SetOutPath "$INSTDIR"
  ; Das Programm kann kurz noch gesperrt sein (gerade beendet) → ein paar Versuche.
  StrCpy $R8 0
  retry:
    ClearErrors
    File "/oname=${APP_EXE}" "${BIN}"
    ${If} ${Errors}
      IntOp $R8 $R8 + 1
      ${If} $R8 < 10
        Sleep 500
        Goto retry
      ${EndIf}
      MessageBox MB_ICONSTOP "${APP_EXE} lässt sich nicht ersetzen. Bitte ${PRODUCT_NAME} schliessen und erneut versuchen." /SD IDOK
      Abort
    ${EndIf}
  File "/oname=LICENSE.txt" "${LICENSE_FILE}"
  File "icon.ico"
  SetOutPath "$INSTDIR\resources"
  FileOpen $R0 "$INSTDIR\resources\package-type" w
  FileWrite $R0 "nsis"
  FileClose $R0
  SetOutPath "$INSTDIR"

  WriteUninstaller "$INSTDIR\${UNINSTALLER}"

  WriteRegStr SHCTX "${INSTALL_REGISTRY_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr SHCTX "${INSTALL_REGISTRY_KEY}" "KeepShortcuts" "true"
  WriteRegStr SHCTX "${INSTALL_REGISTRY_KEY}" "ShortcutName" "${PRODUCT_NAME}"
  ${If} $perMachine == "1"
    StrCpy $R1 "/allusers"
  ${Else}
    StrCpy $R1 "/currentuser"
  ${EndIf}
  WriteRegStr SHCTX "${UNINSTALL_REGISTRY_KEY}" "DisplayName" "${PRODUCT_NAME} ${VERSION}"
  WriteRegStr SHCTX "${UNINSTALL_REGISTRY_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER}" $R1'
  WriteRegStr SHCTX "${UNINSTALL_REGISTRY_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER}" $R1 /S'
  WriteRegStr SHCTX "${UNINSTALL_REGISTRY_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr SHCTX "${UNINSTALL_REGISTRY_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr SHCTX "${UNINSTALL_REGISTRY_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr SHCTX "${UNINSTALL_REGISTRY_KEY}" "HelpLink" "${HOMEPAGE}"
  WriteRegStr SHCTX "${UNINSTALL_REGISTRY_KEY}" "URLInfoAbout" "${HOMEPAGE}"
  WriteRegDWORD SHCTX "${UNINSTALL_REGISTRY_KEY}" "NoModify" 1
  WriteRegDWORD SHCTX "${UNINSTALL_REGISTRY_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $R2 $R3 $R4
  IntFmt $R2 "0x%08X" $R2
  WriteRegDWORD SHCTX "${UNINSTALL_REGISTRY_KEY}" "EstimatedSize" "$R2"

  ; Dateizuordnung .projectnotes (wie APP_ASSOCIATE bei electron-builder)
  WriteRegStr SHCTX "Software\Classes\.projectnotes" "" "${FILE_CLASS}"
  WriteRegStr SHCTX "Software\Classes\${FILE_CLASS}" "" "Project-Notes-Notizbuch"
  WriteRegStr SHCTX "Software\Classes\${FILE_CLASS}\DefaultIcon" "" "$INSTDIR\${APP_EXE},0"
  WriteRegStr SHCTX "Software\Classes\${FILE_CLASS}\shell" "" "open"
  WriteRegStr SHCTX "Software\Classes\${FILE_CLASS}\shell\open" "" "Mit ${PRODUCT_NAME} öffnen"
  WriteRegStr SHCTX "Software\Classes\${FILE_CLASS}\shell\open\command" "" '"$INSTDIR\${APP_EXE}" "%1"'
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'

  ; Verknüpfungen: beim ersten Installieren anlegen, beim Update nur die vorhandenen erneuern
  ; (wer die Desktop-Verknüpfung gelöscht hat, bekommt sie nicht bei jedem Update zurück).
  ${If} $updated == "1"
    ${If} ${FileExists} "$SMPROGRAMS\${PRODUCT_NAME}.lnk"
      CreateShortCut "$SMPROGRAMS\${PRODUCT_NAME}.lnk" "$INSTDIR\${APP_EXE}"
    ${EndIf}
    ${If} ${FileExists} "$DESKTOP\${PRODUCT_NAME}.lnk"
      CreateShortCut "$DESKTOP\${PRODUCT_NAME}.lnk" "$INSTDIR\${APP_EXE}"
    ${EndIf}
  ${Else}
    CreateShortCut "$SMPROGRAMS\${PRODUCT_NAME}.lnk" "$INSTDIR\${APP_EXE}"
    CreateShortCut "$DESKTOP\${PRODUCT_NAME}.lnk" "$INSTDIR\${APP_EXE}"
  ${EndIf}

  ${If} ${Silent}
  ${AndIf} $forceRun == "1"
    Exec '"$INSTDIR\${APP_EXE}"'
  ${EndIf}
SectionEnd

; ------------------------------------------------------------------ Deinstallation

Var unKeepShortcuts
Var unUpdated

Function un.onInit
  ${GetParameters} $R0
  StrCpy $unKeepShortcuts "0"
  StrCpy $unUpdated "0"
  ClearErrors
  ${GetOptions} $R0 "--keep-shortcuts" $R1
  ${IfNot} ${Errors}
    StrCpy $unKeepShortcuts "1"
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "--updated" $R1
  ${IfNot} ${Errors}
    StrCpy $unUpdated "1"
  ${EndIf}
  StrCpy $perMachine "0"
  SetShellVarContext current
  ClearErrors
  ${GetOptions} $R0 "/allusers" $R1
  ${IfNot} ${Errors}
    StrCpy $perMachine "1"
    SetShellVarContext all
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro CLOSE_APP
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\resources\package-type"
  RMDir "$INSTDIR\resources"
  Delete "$INSTDIR\${UNINSTALLER}"
  RMDir "$INSTDIR"

  ${If} $unKeepShortcuts != "1"
    Delete "$SMPROGRAMS\${PRODUCT_NAME}.lnk"
    Delete "$DESKTOP\${PRODUCT_NAME}.lnk"
  ${EndIf}

  ${If} $unUpdated != "1"
    DeleteRegKey SHCTX "Software\Classes\${FILE_CLASS}"
    ReadRegStr $R0 SHCTX "Software\Classes\.projectnotes" ""
    ${If} $R0 == "${FILE_CLASS}"
      DeleteRegKey SHCTX "Software\Classes\.projectnotes"
    ${EndIf}
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ${EndIf}

  DeleteRegKey SHCTX "${UNINSTALL_REGISTRY_KEY}"
  DeleteRegKey SHCTX "${INSTALL_REGISTRY_KEY}"
  ; Benutzerdaten (%APPDATA%\Project Notes) und der Notizordner bleiben immer erhalten.
SectionEnd
