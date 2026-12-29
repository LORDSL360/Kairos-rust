; Kairos's setup: per user, no administrator. Built by tools/dist.sh (makensis -DVERSION=... -DDIST=... -DOUT=...).
; /S installs silently (updates); it starts Kairos again when it was running, and with /OPEN its window too.
; -DTARGET=amd64-unicode makes a 64-bit setup, for a Wine that runs nothing else.
!ifdef TARGET
  Target ${TARGET}
!endif
Unicode true
!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include Sections.nsh
!include x64.nsh
!include WinVer.nsh

Name "Kairos"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Kairos"
InstallDirRegKey HKCU "Software\KairosRust" "Folder"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
ShowInstDetails nevershow
ShowUninstDetails nevershow
BrandingText "Kairos ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Kairos"
VIAddVersionKey FileDescription "Kairos Setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey LegalCopyright "GPL-2.0-or-later"

!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\KairosRust"
!define MUI_ICON "..\assets\app.ico"
!define MUI_UNICON "..\assets\app.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "wizard.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "wizard.bmp"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "header.bmp"
!define MUI_HEADERIMAGE_RIGHT
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\KairosStudio.exe"
!define MUI_LANGDLL_REGISTRY_ROOT HKCU
!define MUI_LANGDLL_REGISTRY_KEY "Software\KairosRust"
!define MUI_LANGDLL_REGISTRY_VALUENAME "SetupLanguage"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGEEX "lang" "Arabic"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "PortugueseBR"
!insertmacro MUI_LANGUAGE "German"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_RESERVEFILE_LANGDLL

LangString SecMain ${LANG_ENGLISH} "Kairos (required)"
LangString SecMain ${LANG_ARABIC} "Kairos (أساسي)"
LangString SecMain ${LANG_SIMPCHINESE} "Kairos（必需）"
LangString SecMain ${LANG_RUSSIAN} "Kairos (обязательно)"
LangString SecMain ${LANG_SPANISH} "Kairos (necesario)"
LangString SecMain ${LANG_PORTUGUESEBR} "Kairos (obrigatório)"
LangString SecMain ${LANG_GERMAN} "Kairos (erforderlich)"
LangString SecMain ${LANG_FRENCH} "Kairos (requis)"
LangString SecDesk ${LANG_ENGLISH} "Desktop shortcut"
LangString SecDesk ${LANG_ARABIC} "اختصار على سطح المكتب"
LangString SecDesk ${LANG_SIMPCHINESE} "桌面快捷方式"
LangString SecDesk ${LANG_RUSSIAN} "Ярлык на рабочем столе"
LangString SecDesk ${LANG_SPANISH} "Acceso directo en el escritorio"
LangString SecDesk ${LANG_PORTUGUESEBR} "Atalho na área de trabalho"
LangString SecDesk ${LANG_GERMAN} "Desktopverknüpfung"
LangString SecDesk ${LANG_FRENCH} "Raccourci sur le bureau"
LangString SecAuto ${LANG_ENGLISH} "Start with Windows"
LangString SecAuto ${LANG_ARABIC} "التشغيل مع بدء Windows"
LangString SecAuto ${LANG_SIMPCHINESE} "随 Windows 启动"
LangString SecAuto ${LANG_RUSSIAN} "Запускать вместе с Windows"
LangString SecAuto ${LANG_SPANISH} "Iniciar con Windows"
LangString SecAuto ${LANG_PORTUGUESEBR} "Iniciar com o Windows"
LangString SecAuto ${LANG_GERMAN} "Mit Windows starten"
LangString SecAuto ${LANG_FRENCH} "Démarrer avec Windows"
LangString Need64 ${LANG_ENGLISH} "Kairos needs 64-bit Windows 10 (2004) or newer."
LangString Need64 ${LANG_ARABIC} "يحتاج Kairos إلى Windows 10 (2004) أو أحدث، بإصدار 64 بت."
LangString Need64 ${LANG_SIMPCHINESE} "Kairos 需要 64 位 Windows 10（2004）或更高版本。"
LangString Need64 ${LANG_RUSSIAN} "Для Kairos нужна 64-разрядная Windows 10 (2004) или новее."
LangString Need64 ${LANG_SPANISH} "Kairos necesita Windows 10 (2004) o posterior de 64 bits."
LangString Need64 ${LANG_PORTUGUESEBR} "O Kairos precisa do Windows 10 (2004) ou mais recente de 64 bits."
LangString Need64 ${LANG_GERMAN} "Kairos benötigt 64-Bit-Windows 10 (2004) oder neuer."
LangString Need64 ${LANG_FRENCH} "Kairos nécessite Windows 10 (2004) ou plus récent en 64 bits."

Var WasRunning
Var Update

; Asks a running Kairos to end by itself (a recording is finished properly), then waits for its files.
!macro StopKairos un
Function ${un}StopKairos
  StrCpy $WasRunning 0
  ; The window first, politely (it writes what is unsaved as a draft), then for certain.
  nsExec::Exec 'taskkill /IM KairosStudio.exe'
  Pop $0
  ${If} $0 = 0
    Sleep 1500
    nsExec::Exec 'taskkill /IM KairosStudio.exe /F'
    Pop $0
  ${EndIf}
  System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Local\KairosRust.Engine") p .r0'
  ${If} $0 <> 0
    System::Call 'kernel32::CloseHandle(p r0)'
    StrCpy $WasRunning 1
    ${If} ${FileExists} "$INSTDIR\Kairos.exe"
      nsExec::Exec '"$INSTDIR\Kairos.exe" --exit'
      Pop $0
    ${EndIf}
  ${EndIf}
  StrCpy $1 0
  ${Do}
    ClearErrors
    ${IfNot} ${FileExists} "$INSTDIR\Kairos.exe"
      ${ExitDo}
    ${EndIf}
    FileOpen $0 "$INSTDIR\Kairos.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    Sleep 250
    IntOp $1 $1 + 1
  ${LoopUntil} $1 >= 80
FunctionEnd
!macroend
!insertmacro StopKairos ""
!insertmacro StopKairos "un."

Function .onInit
  ${WinVerGetBuild} $0
  ${IfNot} ${RunningX64}
  ${OrIf} $0 < 19041
    MessageBox MB_OK|MB_ICONSTOP "$(Need64)" /SD IDOK
    Abort
  ${EndIf}
  !insertmacro MUI_LANGDLL_DISPLAY
  StrCpy $Update 0
  ReadRegStr $0 HKCU "Software\KairosRust" "Folder"
  ${If} $0 != ""
    StrCpy $Update 1
  ${EndIf}
  Call Boxes
FunctionEnd

; A folder with other things in it is not Kairos's to clear: it takes one of its own inside.
Function OwnFolder
  ${IfNot} ${FileExists} "$INSTDIR\KairosStudio.exe"
  ${AndIfNot} ${FileExists} "$INSTDIR\Kairos.exe"
    ${DirState} "$INSTDIR" $0
    ${If} $0 = 1
      StrCpy $INSTDIR "$INSTDIR\Kairos"
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "$(SecMain)" Main
  SectionIn RO
  Call OwnFolder
  Call StopKairos
  ; Still running (a long recording being finished): nothing is touched rather than half of it.
  ${If} $1 >= 80
    SetErrorLevel 2
    Abort
  ${EndIf}
  SetOutPath "$INSTDIR"
  RMDir /r "$INSTDIR\assets"
  File /r "${DIST}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "Software\KairosRust" "Folder" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "DisplayName" "Kairos"
  WriteRegStr HKCU "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST}" "DisplayIcon" "$INSTDIR\KairosStudio.exe"
  WriteRegStr HKCU "${UNINST}" "Publisher" "Kairos"
  WriteRegStr HKCU "${UNINST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINST}" "EstimatedSize" $0
  CreateShortcut "$SMPROGRAMS\Kairos.lnk" "$INSTDIR\KairosStudio.exe"
SectionEnd

Section "$(SecDesk)" Desk
  CreateShortcut "$DESKTOP\Kairos.lnk" "$INSTDIR\KairosStudio.exe"
SectionEnd

Section "$(SecAuto)" Auto
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Kairos" '"$INSTDIR\Kairos.exe" --background'
SectionEnd

Section -After
  ${If} ${Silent}
    ${If} $WasRunning = 1
      Exec '"$INSTDIR\Kairos.exe" --background'
    ${EndIf}
    ; An update asked for in the window brings it back.
    ${GetParameters} $0
    ClearErrors
    ${GetOptions} $0 "/OPEN" $1
    ${IfNot} ${Errors}
      Exec '"$INSTDIR\KairosStudio.exe"'
    ${EndIf}
  ${ElseIf} ${SectionIsSelected} ${Auto}
    ; The recorder keeps the choice in its settings.
    Exec '"$INSTDIR\Kairos.exe" --background --autostart-on'
  ${Else}
    Exec '"$INSTDIR\Kairos.exe" --background --autostart-off'
  ${EndIf}
SectionEnd

; Over an installed one the boxes show what is there; a silent update leaves both alone.
Function Boxes
  ${If} $Update = 1
    ${If} ${Silent}
    ${OrIfNot} ${FileExists} "$DESKTOP\Kairos.lnk"
      !insertmacro UnselectSection ${Desk}
    ${EndIf}
    ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Kairos"
    ${If} ${Silent}
    ${OrIf} $0 == ""
      !insertmacro UnselectSection ${Auto}
    ${EndIf}
  ${EndIf}
FunctionEnd

Function un.onInit
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

; Clips, settings and drafts stay (the clean-up says what goes).
Section "Uninstall"
  Call un.StopKairos
  nsExec::Exec '"$INSTDIR\KairosStudio.exe" --uninstall-cleanup'
  Pop $0
  RMDir /r "$INSTDIR\assets"
  RMDir /r "$INSTDIR\licenses"
  Delete "$INSTDIR\Kairos.exe"
  Delete "$INSTDIR\KairosStudio.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Kairos.lnk"
  Delete "$DESKTOP\Kairos.lnk"
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Kairos"
  ${If} $0 == '"$INSTDIR\Kairos.exe" --background'
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Kairos"
  ${EndIf}
  DeleteRegKey HKCU "${UNINST}"
  DeleteRegKey HKCU "Software\KairosRust"
SectionEnd
