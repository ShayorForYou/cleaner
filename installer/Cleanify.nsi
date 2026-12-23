; Cleanify, Windows installer (NSIS 3, Unicode).
;
; Build with release.sh, or by hand:
;   makensis -DVERSION=1.0.0 -DEXE=/abs/path/Cleanify.exe -DOUTFILE=/abs/path/Cleanify-Setup-x64.exe installer/Cleanify.nsi
;
; Installs for the current user only, so it never asks for administrator rights:
;   * Cleanify.exe in %LOCALAPPDATA%\Programs\Cleanify
;   * a Start menu shortcut, and an entry in Settings > Apps with an uninstaller
; Uninstalling also removes the settings and the history, and the entry that starts Cleanify with Windows.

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
  !error "Pass -DEXE=<path to the built Cleanify.exe>"
!endif
!ifndef OUTFILE
  !define OUTFILE "Cleanify-Setup-x64.exe"
!endif
!ifndef ICON
  !define ICON "${__FILEDIR__}/../assets/app.ico"
!endif

!define APP        "Cleanify"
!define EXE_NAME   "Cleanify.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Cleanify"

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
  FindWindow $0 "CleanifyWindow"
  ${If} $0 <> 0
    SendMessage $0 ${WM_CLOSE} 1 0 /TIMEOUT=3000
    Sleep 600
    nsExec::Exec '"$SYSDIR\taskkill.exe" /F /IM ${EXE_NAME}'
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
SectionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Section "Uninstall"
  !insertmacro CLOSE_RUNNING
  nsExec::Exec '"$INSTDIR\${EXE_NAME}" --forget'
  Pop $0

  ; Only files that belong to Cleanify, by name: the folder may hold something else.
  Delete "$INSTDIR\${EXE_NAME}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir  "$INSTDIR"
  Delete "$APPDATA\${APP}\settings.txt"
  Delete "$APPDATA\${APP}\settings.txt.new"
  Delete "$APPDATA\${APP}\history.txt"
  Delete "$APPDATA\${APP}\history.txt.new"
  Delete "$APPDATA\${APP}\log.txt"
  RMDir  "$APPDATA\${APP}"

  Delete "$SMPROGRAMS\${APP}.lnk"
  DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd
