; The installer. It is made with NSIS (https://nsis.sourceforge.io):
;   python tools/installer/make.py
;
; It is for one person and needs no administrator: the program updates itself later, so its folder must be writable.
; Programs that are running are never stopped. Their files are moved aside, as the updates of the program do it.

Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32

!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include WordFunc.nsh
!include WinVer.nsh
!include x64.nsh
!include Win\COM.nsh

!define APP "Texture Maker"
!define MAKER "PCL Studios"
!define PAGE "https://github.com/fsiuhgshiqoih32/texture-maker"
!define LIST "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"

Name "${APP}"
Caption "${APP} ${VERSION}"
BrandingText " "
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "${LIST}" "InstallLocation"
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "${APP}"
VIAddVersionKey FileDescription "${APP} Setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey CompanyName "${MAKER}"
VIAddVersionKey LegalCopyright "Copyright (c) 2026 ${MAKER}. MIT License."

Var Stamp ; the end of the name of a file that was moved aside: digits, as in src/update.rs, which removes them later
Var Busy  ; an older copy is running
Var Last  ; what the last page says

!define MUI_ICON "..\..\assets\icon.ico"
!define MUI_UNICON "..\..\assets\icon.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "head.bmp"
!define MUI_HEADERIMAGE_BITMAP_STRETCH AspectFitHeight
!define MUI_WELCOMEFINISHPAGE_BITMAP "side.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP_STRETCH AspectFitHeight
!define MUI_ABORTWARNING
!define MUI_ABORTWARNING_TEXT "Stop here? ${APP} is not installed yet."

!define MUI_WELCOMEPAGE_TITLE "${APP} ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "Seamless textures for games and 3D: 1491 ready-made ones, and the tools to make your own.$\r$\n$\r$\nThis puts it on your computer, just for you. No administrator is needed.$\r$\n$\r$\nPress Next to go on.$\r$\n$\r$\nMade by ${MAKER}."
!insertmacro MUI_PAGE_WELCOME

!define MUI_PAGE_HEADER_TEXT "Where should it go?"
!define MUI_PAGE_HEADER_SUBTEXT "The suggested folder is right for nearly everybody."
!define MUI_DIRECTORYPAGE_TEXT_TOP "Textures and materials you make are kept somewhere else, in your documents, so this folder only holds the program."
!define MUI_DIRECTORYPAGE_TEXT_DESTINATION "Folder"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckFolder
!insertmacro MUI_PAGE_DIRECTORY

!define MUI_PAGE_HEADER_TEXT "Installing"
!define MUI_PAGE_HEADER_SUBTEXT "This takes a few seconds."
!define MUI_INSTFILESPAGE_FINISHHEADER_TEXT "Installed"
!define MUI_INSTFILESPAGE_FINISHHEADER_SUBTEXT "Everything is in place."
!insertmacro MUI_PAGE_INSTFILES

!define MUI_FINISHPAGE_TITLE "${APP} is ready"
!define MUI_FINISHPAGE_TEXT "$Last"
!define MUI_FINISHPAGE_TEXT_LARGE
!define MUI_FINISHPAGE_BUTTON "Finish"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Open ${APP}"
!define MUI_FINISHPAGE_RUN_FUNCTION OpenIt
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Put an icon on the desktop"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION DesktopIcon
!insertmacro MUI_PAGE_FINISH

!define MUI_PAGE_HEADER_TEXT "Remove ${APP}"
!define MUI_PAGE_HEADER_SUBTEXT "The program goes, your work stays."
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Your textures, materials and settings are not touched. The textures and materials are in your documents, in the folder ${APP}."
!define MUI_UNCONFIRMPAGE_TEXT_LOCATION "Folder"
!insertmacro MUI_UNPAGE_CONFIRM
!define MUI_PAGE_HEADER_TEXT "Removing"
!define MUI_PAGE_HEADER_SUBTEXT "This takes a moment."
!define MUI_INSTFILESPAGE_FINISHHEADER_TEXT "Removed"
!define MUI_INSTFILESPAGE_FINISHHEADER_SUBTEXT "Your textures, materials and settings are still there."
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "${APP} needs Windows 10 or 11, 64-bit." /SD IDOK
    SetErrorLevel 3
    Quit
  ${EndIf}
FunctionEnd

Function CheckFolder
  ; Never spread the files among those of something else.
  ${If} ${FileExists} "$INSTDIR\*.*"
  ${AndIfNot} ${FileExists} "$INSTDIR\${APP}.exe"
    ${DirState} "$INSTDIR" $0
    ${GetFileName} "$INSTDIR" $1
    ${If} $0 == 1
    ${AndIf} $1 != "${APP}"
      StrCpy $INSTDIR "$INSTDIR\${APP}"
    ${EndIf}
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\*.*"
    StrCpy $1 1
  ${Else}
    StrCpy $1 0
  ${EndIf}
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\try.tmp" w
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONEXCLAMATION "Nothing can be written to this folder:$\r$\n$INSTDIR$\r$\n$\r$\nChoose another one, for example$\r$\n$LOCALAPPDATA\Programs\${APP}" /SD IDOK
    Abort
  ${EndIf}
  FileClose $0
  Delete "$INSTDIR\try.tmp"
  ${If} $1 == 0
    RMDir "$INSTDIR"
  ${EndIf}
  ; The program may have updated itself to a newer version than this one.
  ${If} ${FileExists} "$INSTDIR\${APP}.exe"
    ${GetFileVersion} "$INSTDIR\${APP}.exe" $0
    ${VersionCompare} "$0" "${VERSION}.0" $1
    StrCpy $0 $0 -2 ; three numbers are enough to show
    ${If} $1 == 1
    ${AndIf} ${Cmd} `MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "A newer version is already there: $0$\r$\n$\r$\nGo back to ${VERSION}?" /SD IDNO IDNO`
      ${If} ${Silent}
        SetErrorLevel 4
      ${EndIf}
      Abort
    ${EndIf}
  ${EndIf}
FunctionEnd

!macro Aside NAME
  ${Do}
    ${If} ${FileExists} "$INSTDIR\${NAME}"
      ClearErrors
      Rename "$INSTDIR\${NAME}" "$INSTDIR\${NAME}.old-$Stamp"
      ${IfNot} ${Errors}
        ${ExitDo}
      ${EndIf}
      ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Another program holds this file, so it cannot be replaced:$\r$\n$INSTDIR\${NAME}$\r$\n$\r$\nClose ${APP} and the AI apps that use it, then press Retry." /SD IDCANCEL IDCANCEL`
        SetErrorLevel 7
        Abort "Nothing was changed." ; .onInstFailed puts back what was moved
      ${EndIf}
    ${Else}
      ${ExitDo}
    ${EndIf}
  ${Loop}
!macroend

!macro Done NAME
  ${If} ${FileExists} "$INSTDIR\${NAME}.old-$Stamp"
    ClearErrors
    Delete "$INSTDIR\${NAME}.old-$Stamp"
    ${If} ${Errors}
      StrCpy $Busy 1
    ${EndIf}
  ${EndIf}
!macroend

!macro Back NAME
  ${If} ${FileExists} "$INSTDIR\${NAME}.old-$Stamp"
    Delete "$INSTDIR\${NAME}"
    Rename "$INSTDIR\${NAME}.old-$Stamp" "$INSTDIR\${NAME}"
  ${EndIf}
!macroend

Section
  ${If} ${Silent}
    Call CheckFolder
  ${EndIf}
  System::Call 'kernel32::GetTickCount()i.r0'
  IntOp $Stamp $0 & 0x7FFFFFFF
  StrCpy $Busy 0

  SetOutPath "$INSTDIR"
  !insertmacro Aside "${APP}.exe"
  !insertmacro Aside "texmaker.exe"
  File /r "${FILES}\*.*"
  !insertmacro Done "${APP}.exe"
  !insertmacro Done "texmaker.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Was it in another folder before? Then it moves.
  ReadRegStr $0 HKCU "${LIST}" "InstallLocation"
  ${If} $0 != ""
  ${AndIf} $0 != "$INSTDIR"
  ${AndIf} ${FileExists} "$0\Uninstall.exe"
    ExecWait '"$0\Uninstall.exe" /S _?=$0' $1
    ${If} $1 == 0
      Delete "$0\Uninstall.exe"
      RMDir "$0"
    ${EndIf}
  ${EndIf}

  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${APP}.exe" "" "$INSTDIR\${APP}.exe" 0 SW_SHOWNORMAL "" "Make seamless textures"

  ; No DisplayVersion: it would be wrong as soon as the program has updated itself.
  WriteRegStr HKCU "${LIST}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${LIST}" "DisplayIcon" "$INSTDIR\${APP}.exe"
  WriteRegStr HKCU "${LIST}" "Publisher" "${MAKER}"
  WriteRegStr HKCU "${LIST}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${LIST}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${LIST}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKCU "${LIST}" "URLInfoAbout" "${PAGE}"
  WriteRegDWORD HKCU "${LIST}" "NoModify" 1
  WriteRegDWORD HKCU "${LIST}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${LIST}" "EstimatedSize" $0

  StrCpy $Last "You find it in the Start menu. When there is a new version, the program says so and gets it with one click.$\r$\n$\r$\nTo use it with Claude or another AI, open it and press the button at the bottom left."
  ${If} $Busy == 1
    StrCpy $Last "You find it in the Start menu.$\r$\n$\r$\n${APP} was running, or an AI was using it. Close it and open it again to get version ${VERSION}."
  ${EndIf}
SectionEnd

Function .onInstFailed
  !insertmacro Back "${APP}.exe"
  !insertmacro Back "texmaker.exe"
FunctionEnd

; Through Explorer, so that it never runs as administrator, even if this was started as one.
Function OpenIt
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\${APP}.exe"'
FunctionEnd

Function DesktopIcon
  SetOutPath "$INSTDIR"
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${APP}.exe" "" "$INSTDIR\${APP}.exe" 0 SW_SHOWNORMAL "" "Make seamless textures"
FunctionEnd

; Remove a file. If it is running, move it out of the way: what runs goes on, and Windows clears that folder.
!macro Gone NAME
  ClearErrors
  Delete "$INSTDIR\${NAME}"
  ${If} ${Errors}
    GetTempFileName $0
    Delete $0
    ClearErrors
    Rename "$INSTDIR\${NAME}" $0
    ${If} ${Errors}
      MessageBox MB_OK|MB_ICONINFORMATION "Another program holds this file. You can delete it yourself later:$\r$\n$INSTDIR\${NAME}" /SD IDOK
    ${EndIf}
  ${EndIf}
!macroend

; Remove a shortcut that leads to this copy.
!macro Unlink FILE
  StrCpy $2 ""
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${FILE}",${STGM_READ})'
      ${IShellLink::GetPath} $0 '(.r2,${NSIS_MAX_STRLEN},p0,0)'
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
  ${If} $2 == "$INSTDIR\${APP}.exe"
    Delete "${FILE}"
  ${EndIf}
!macroend

Section Uninstall
  ; Only a folder that holds the program, or one that the list of programs still names.
  ReadRegStr $0 HKCU "${LIST}" "InstallLocation"
  ${If} $0 != "$INSTDIR"
  ${AndIfNot} ${FileExists} "$INSTDIR\${APP}.exe"
  ${AndIfNot} ${FileExists} "$INSTDIR\texmaker.exe"
    MessageBox MB_OK|MB_ICONSTOP "${APP} is not in this folder:$\r$\n$INSTDIR" /SD IDOK
    SetErrorLevel 5
    Abort
  ${EndIf}
  again:
  ${If} ${FileExists} "$INSTDIR\${APP}.exe"
    ClearErrors
    FileOpen $0 "$INSTDIR\${APP}.exe" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${APP} is still open. Close it, then press Retry." /SD IDCANCEL IDRETRY again
      SetErrorLevel 6
      Abort "${APP} is still open. Nothing was removed."
    ${EndIf}
    FileClose $0
  ${EndIf}

  ; By name, so that nothing else in the folder is lost.
  !insertmacro Gone "${APP}.exe"
  !insertmacro Gone "texmaker.exe"
  Delete "$INSTDIR\texture-maker.mcpb"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\CHANGES.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  Delete "$INSTDIR\docs\*.png"
  Delete "$INSTDIR\docs\*.jpg"
  ; what updates left behind
  FindFirst $1 $2 "$INSTDIR\*.old-*"
  ${DoWhile} $2 != ""
    ClearErrors
    Delete "$INSTDIR\$2"
    ${If} ${Errors}
      GetTempFileName $0
      Delete $0
      Rename "$INSTDIR\$2" $0
    ${EndIf}
    FindNext $1 $2
  ${Loop}
  FindClose $1
  Delete "$INSTDIR\docs\*.old-*"
  RMDir "$INSTDIR\docs"
  Delete "$INSTDIR\Uninstall.exe"
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"

  ; The shortcuts and the entry in the list of programs, unless they belong to another copy.
  !insertmacro Unlink "$SMPROGRAMS\${APP}.lnk"
  !insertmacro Unlink "$DESKTOP\${APP}.lnk"
  ReadRegStr $0 HKCU "${LIST}" "InstallLocation"
  ${If} $0 == "$INSTDIR"
    DeleteRegKey HKCU "${LIST}"
  ${EndIf}
SectionEnd
