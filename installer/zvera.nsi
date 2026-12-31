Unicode true
!ifndef VERSION
  !define VERSION "0.0.0"
!endif
Name "zvera ${VERSION}"
OutFile "..\dist\zvera-setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\zvera"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!define MUI_FINISHPAGE_RUN "$INSTDIR\zvera.exe"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "zvera (required)" SecMain
  SectionIn RO
  nsExec::Exec 'taskkill /IM zvera.exe /F'
  SetOutPath "$INSTDIR"
  File "..\target\release\zvera.exe"
  File "..\LICENSE"
  CreateShortCut "$SMPROGRAMS\zvera.lnk" "$INSTDIR\zvera.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera" "DisplayName" "zvera"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera" "Publisher" "pinchmark"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera" "URLInfoAbout" "https://github.com/pinchmark/zvera"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera" "DisplayIcon" "$INSTDIR\zvera.exe"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera" "NoModify" 1
SectionEnd

Section "Start with Windows" SecAuto
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "zvera" '"$INSTDIR\zvera.exe"'
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /IM zvera.exe /F'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "zvera"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\zvera"
  Delete "$SMPROGRAMS\zvera.lnk"
  Delete "$INSTDIR\zvera.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
