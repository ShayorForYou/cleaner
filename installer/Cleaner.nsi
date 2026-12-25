; Cleaner, Windows installer (NSIS 3, Unicode).
;
; Build with release.sh, or by hand:
;   makensis -DVERSION=1.0.0 -DEXE=/abs/path/Cleaner.exe -DOUTFILE=/abs/path/Cleaner-Setup-x64.exe installer/Cleaner.nsi
;
; Installs for the current user only, so it never asks for administrator rights:
;   * Cleaner.exe in %LOCALAPPDATA%\Programs\Cleaner
;   * a Start menu shortcut, and an entry in Settings > Apps with an uninstaller
; Uninstalling also removes the settings and the history, and the entry that starts Cleaner with Windows.

Unicode true
ManifestDPIAware true
ManifestSupportedOS Win10

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"

!ifndef VERSION
  !define VERSION "1.0.0"
!endif
!ifndef EXE
  !error "Pass -DEXE=<path to the built Cleaner.exe>"
!endif
!ifndef OUTFILE
  !define OUTFILE "Cleaner-Setup-x64.exe"
!endif
!ifndef ICON
  !define ICON "${__FILEDIR__}/../assets/app.ico"
!endif

; The uninstaller is made here and packed at once, so this is the only moment to sign it.
!ifdef SIGN
  !uninstfinalize '"${BASH}" "${SIGN}" "%1"' = 0
!endif

!define APP        "Cleaner"
!define EXE_NAME   "Cleaner.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Cleaner"

Name "${APP}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText " "
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName"     "${APP}"
VIAddVersionKey "CompanyName"     "${APP}"
VIAddVersionKey "FileDescription" "${APP} Setup"
VIAddVersionKey "FileVersion"     "${VERSION}"
VIAddVersionKey "ProductVersion"  "${VERSION}"
VIAddVersionKey "LegalCopyright"  "Copyright © 2026 ${APP}"

!define MUI_ICON   "${ICON}"
!define MUI_UNICON "${ICON}"

!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "${APP} is installed"
!define MUI_FINISHPAGE_TEXT "Open it any time from the Start menu."
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE_NAME}"
!define MUI_FINISHPAGE_RUN_TEXT "Open ${APP} now"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Asks a running copy to leave, which lets it save its settings, and ends it if it does not.
!macro CLOSE_RUNNING
  FindWindow $0 "CleanerWindow"
  ${If} $0 <> 0
    ; By number, not by name: another program may be called the same.
    System::Call 'user32::GetWindowThreadProcessId(p r0, *i .r1)'
    SendMessage $0 ${WM_CLOSE} 1 0 /TIMEOUT=3000
    Sleep 600
    nsExec::Exec '"$SYSDIR\taskkill.exe" /F /PID $1'
    Pop $0
    Sleep 300
  ${EndIf}
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${APP} needs 64-bit Windows 10 or 11." /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
FunctionEnd

Section "${APP}"
  !insertmacro CLOSE_RUNNING
  SetOutPath "$INSTDIR"
  File "/oname=${EXE_NAME}" "${EXE}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\${EXE_NAME}" 0

  WriteRegStr   HKCU "${UNINST_KEY}" "DisplayName"          "${APP}"
  WriteRegStr   HKCU "${UNINST_KEY}" "DisplayVersion"       "${VERSION}"
  WriteRegStr   HKCU "${UNINST_KEY}" "Publisher"            "${APP}"
  WriteRegStr   HKCU "${UNINST_KEY}" "DisplayIcon"          '"$INSTDIR\${EXE_NAME}",0'
  WriteRegStr   HKCU "${UNINST_KEY}" "InstallLocation"      "$INSTDIR"
  WriteRegStr   HKCU "${UNINST_KEY}" "UninstallString"      '"$INSTDIR\Uninstall.exe"'
  WriteRegStr   HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" $0

  ; Cleaner updates itself with /S and one of these, and wants to be open again afterwards, as it was.
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/OPEN" $1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\${EXE_NAME}"'
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/TRAY" $1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\${EXE_NAME}" --background'
  ${EndIf}
SectionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Section "Uninstall"
  !insertmacro CLOSE_RUNNING
  nsExec::Exec '"$INSTDIR\${EXE_NAME}" --forget'
  Pop $0

  ; Only files that belong to Cleaner, by name: the folder may hold something else.
  Delete "$INSTDIR\${EXE_NAME}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir  "$INSTDIR"
  Delete "$APPDATA\${APP}\settings.txt"
  Delete "$APPDATA\${APP}\settings.txt.new"
  Delete "$APPDATA\${APP}\history.txt"
  Delete "$APPDATA\${APP}\history.txt.new"
  Delete "$APPDATA\${APP}\index.bin"
  Delete "$APPDATA\${APP}\index.new"
  Delete "$APPDATA\${APP}\folders.bin"
  Delete "$APPDATA\${APP}\folders.new"
  Delete "$APPDATA\${APP}\sizes.txt"
  Delete "$APPDATA\${APP}\sizes.txt.new"
  Delete "$APPDATA\${APP}\log.txt"
  RMDir  "$APPDATA\${APP}"

  Delete "$SMPROGRAMS\${APP}.lnk"
  DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd
