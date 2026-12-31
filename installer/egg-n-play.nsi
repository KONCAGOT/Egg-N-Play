; Installer of Egg-N-Play. Built by scripts/make-installer.mjs, which gives VERSION, PROGRAM and OUT.
Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define NAME "Egg-N-Play"
!define MAKER "KONCAGOT STUDIOS"
!define EXE "${NAME}.exe"
!define AUMID "app.eggnplay.desktop"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${AUMID}"
!include MUI2.nsh
!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh
Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${NAME}"
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "${NAME}"
VIAddVersionKey FileDescription "${NAME}"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey CompanyName "${MAKER}"
VIAddVersionKey LegalCopyright "${MAKER}"
!define MUI_ICON "..\assets\icono.ico"
!define MUI_UNICON "..\assets\icono.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "lateral.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "lateral.bmp"
!define MUI_LANGDLL_WINDOWTITLE "${NAME}"
!define MUI_LANGDLL_INFO "Language  /  Idioma  /  Langue  /  Lingua  /  言語  /  语言"
!define MUI_LANGDLL_ALLLANGUAGES
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "$(egg_DONE_TITLE)"
!define MUI_FINISHPAGE_TEXT "$(egg_DONE_TEXT)"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "$(egg_DONE_RUN)"
!insertmacro MUI_PAGE_FINISH
!define MUI_WELCOMEPAGE_TITLE "$(egg_UN_TITLE)"
!define MUI_WELCOMEPAGE_TEXT "$(egg_UN_TEXT)"
!insertmacro MUI_UNPAGE_WELCOME
!insertmacro MUI_UNPAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "$(egg_UN_DONE_TITLE)"
!define MUI_FINISHPAGE_TEXT "$(egg_UN_DONE_TEXT)"
!insertmacro MUI_UNPAGE_FINISH
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SpanishInternational"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "PortugueseBR"
!insertmacro MUI_LANGUAGE "Japanese"
!insertmacro MUI_LANGUAGE "Italian"
!insertmacro MUI_LANGUAGE "SimpChinese"
!include "..\dist\installer-texts.nsh"

; Waits until the app is closed. It is never killed, because it may be saving a world.
!macro WaitClosed un
Function ${un}WaitClosed
  again:
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${EXE}" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(egg_RUNNING)" /SD IDCANCEL IDRETRY again
      SetErrorLevel 2
      Quit
    ${EndIf}
    FileClose $0
  ${EndIf}
FunctionEnd
!macroend
!insertmacro WaitClosed ""
!insertmacro WaitClosed "un."

Function .onInit
  ${IfNot} ${RunningX64}
    Quit
  ${EndIf}
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd

Section
  SetShellVarContext current
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $0 == ""
    ; The same place, as Windows shows it to a 32-bit program like this one.
    ReadRegStr $0 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${EndIf}
  ReadRegStr $1 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $0 == "0.0.0.0"
    StrCpy $0 ""
  ${EndIf}
  ${If} $1 == "0.0.0.0"
    StrCpy $1 ""
  ${EndIf}
  ${If} "$0$1" == ""
    ${If} ${Silent}
      SetErrorLevel 5
      Quit
    ${EndIf}
    MessageBox MB_OK|MB_ICONINFORMATION "$(egg_NEEDS_WEBVIEW)"
    ExecShell open "https://developer.microsoft.com/microsoft-edge/webview2/"
    SetErrorLevel 5
    Quit
  ${EndIf}
  Call WaitClosed
  SetOutPath "$INSTDIR"
  File "/oname=${EXE}" "${PROGRAM}\${EXE}"
  File /nonfatal "${PROGRAM}\WebView2Loader.dll"
  File "..\dist\LICENSES.txt"
  WriteUninstaller "$INSTDIR\Uninstall ${NAME}.exe"
  FileOpen $0 "$INSTDIR\installer-language.txt" w
  FileWrite $0 "$LANGUAGE"
  FileClose $0
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${EXE}"
  CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${EXE}"
  ; Lets Windows join the shortcut, the window and the notices as one app.
  nsExec::Exec '"$INSTDIR\${EXE}" --shortcut-id "$SMPROGRAMS\${NAME}.lnk" "$DESKTOP\${NAME}.lnk"'
  Pop $0
  WriteRegStr HKCU "${KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${KEY}" "Publisher" "${MAKER}"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall ${NAME}.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall ${NAME}.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  SectionGetSize 0 $0
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
SectionEnd

Function un.onInit
  ClearErrors
  FileOpen $0 "$INSTDIR\installer-language.txt" r
  ${IfNot} ${Errors}
    FileRead $0 $1
    FileClose $0
    ${If} $1 > 0
      StrCpy $LANGUAGE $1
    ${EndIf}
  ${EndIf}
FunctionEnd

Section Uninstall
  SetShellVarContext current
  Call un.WaitClosed
  ${IfNot} ${Silent}
    ReadINIStr $R7 "$APPDATA\${NAME}\carpeta.ini" "farm" "folder"
    ${If} $R7 != ""
    ${AndIf} ${FileExists} "$R7\.egg-n-play"
      MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "$(egg_ASK)$R7" /SD IDNO IDNO keep
      MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "$(egg_SURE)" /SD IDNO IDNO keep
      ; The program does it. RMDir /r would go through a link to another folder, such as a world kept on another disk, and empty it.
      nsExec::Exec '"$INSTDIR\${EXE}" --remove-farm "$R7"'
      Pop $0
      RMDir /r "$APPDATA\${NAME}"
    ${EndIf}
  ${EndIf}
  keep:
  RMDir /r "$APPDATA\${NAME}\webview"
  ; Only our own files, one by one. Anything else in the folder belongs to the person.
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\LICENSES.txt"
  Delete "$INSTDIR\installer-language.txt"
  Delete "$INSTDIR\Uninstall ${NAME}.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
