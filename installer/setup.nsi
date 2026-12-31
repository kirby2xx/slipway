; Per-user installer: no admin prompt. Slipway.exe is replaced, your data is left alone.
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
Name "Slipway"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Slipway"
RequestExecutionLevel user
SetCompressor /SOLID lzma
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Slipway"
VIAddVersionKey FileDescription "Slipway Setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey LegalCopyright "GPL-3.0-or-later"
!define MUI_ICON "slipway.ico"
!define MUI_UNICON "slipway.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Slipway.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!define UN "Software\Microsoft\Windows\CurrentVersion\Uninstall\Slipway"
!define CAP "Software\Clients\StartMenuInternet\Slipway"

!macro CloseSlipway un
Function ${un}CloseSlipway
  StrCpy $1 0
  loop:
    FindWindow $0 "SlipwayMain"
    ${If} $0 == 0
      FindWindow $0 "SlipwayPrivate"
    ${EndIf}
    ${If} $0 != 0
      SendMessage $0 16 0 0 /TIMEOUT=3000
    ${EndIf}
    IfFileExists "$INSTDIR\Slipway.exe" 0 done
    ClearErrors
    FileOpen $2 "$INSTDIR\Slipway.exe" a
    IfErrors 0 free
    Sleep 500
    IntOp $1 $1 + 1
    IntCmp $1 30 0 loop 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "Slipway is still open. Close every Slipway window, then run this again." /SD IDOK
    Abort
  free:
    FileClose $2
  done:
FunctionEnd
!macroend
!insertmacro CloseSlipway ""
!insertmacro CloseSlipway "un."

Section
  Call CloseSlipway
  SetOutPath "$INSTDIR"
  File "..\dist\app\Slipway.exe"
  File "..\dist\app\WebView2Loader.dll"
  File "..\LICENSE.txt"
  File "..\THIRD-PARTY.md"
  SetOutPath "$INSTDIR\lists"
  File "..\lists\*.*"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Slipway.lnk" "$INSTDIR\Slipway.exe"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/RELAUNCH" $R1
  ${If} ${Errors}
    CreateShortcut "$DESKTOP\Slipway.lnk" "$INSTDIR\Slipway.exe"
  ${EndIf}
  ; Lets Windows offer Slipway as a default browser
  WriteRegStr HKCU "Software\Classes\SlipwayHTML" "" "Slipway Document"
  WriteRegStr HKCU "Software\Classes\SlipwayHTML\DefaultIcon" "" "$INSTDIR\Slipway.exe,0"
  WriteRegStr HKCU "Software\Classes\SlipwayHTML\shell\open\command" "" '"$INSTDIR\Slipway.exe" "%1"'
  WriteRegStr HKCU "${CAP}" "" "Slipway"
  WriteRegStr HKCU "${CAP}\DefaultIcon" "" "$INSTDIR\Slipway.exe,0"
  WriteRegStr HKCU "${CAP}\shell\open\command" "" '"$INSTDIR\Slipway.exe"'
  WriteRegStr HKCU "${CAP}\Capabilities" "ApplicationName" "Slipway"
  WriteRegStr HKCU "${CAP}\Capabilities" "ApplicationDescription" "A clean, fast browser"
  WriteRegStr HKCU "${CAP}\Capabilities" "ApplicationIcon" "$INSTDIR\Slipway.exe,0"
  WriteRegStr HKCU "${CAP}\Capabilities\StartMenu" "StartMenuInternet" "Slipway"
  WriteRegStr HKCU "${CAP}\Capabilities\URLAssociations" "http" "SlipwayHTML"
  WriteRegStr HKCU "${CAP}\Capabilities\URLAssociations" "https" "SlipwayHTML"
  WriteRegStr HKCU "${CAP}\Capabilities\FileAssociations" ".html" "SlipwayHTML"
  WriteRegStr HKCU "${CAP}\Capabilities\FileAssociations" ".htm" "SlipwayHTML"
  WriteRegStr HKCU "${CAP}\Capabilities\FileAssociations" ".pdf" "SlipwayHTML"
  WriteRegStr HKCU "Software\RegisteredApplications" "Slipway" "${CAP}\Capabilities"
  WriteRegStr HKCU "${UN}" "DisplayName" "Slipway"
  WriteRegStr HKCU "${UN}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UN}" "Publisher" "kirby2xx"
  WriteRegStr HKCU "${UN}" "DisplayIcon" "$INSTDIR\Slipway.exe,0"
  WriteRegStr HKCU "${UN}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UN}" "NoModify" 1
  WriteRegDWORD HKCU "${UN}" "NoRepair" 1
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ClearErrors
  ${GetOptions} $R0 "/RELAUNCH" $R1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\Slipway.exe" --updated'
  ${EndIf}
SectionEnd

Section Uninstall
  Call un.CloseSlipway
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Also delete your Slipway bookmarks, history and saved passwords?" /SD IDNO IDNO keep
    RMDir /r "$LOCALAPPDATA\Slipway"
  keep:
  RMDir /r "$INSTDIR\lists"
  Delete "$INSTDIR\Slipway.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Slipway.lnk"
  Delete "$DESKTOP\Slipway.lnk"
  DeleteRegKey HKCU "${UN}"
  DeleteRegKey HKCU "${CAP}"
  DeleteRegKey HKCU "Software\Classes\SlipwayHTML"
  DeleteRegValue HKCU "Software\RegisteredApplications" "Slipway"
SectionEnd
