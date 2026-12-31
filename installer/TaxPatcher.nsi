; TaxPatcher installer (NSIS 3)
;
; Produces TaxPatcher_Setup.exe. Offline only: no download, no update check, no telemetry.
; The installer never elevates the application itself: the application runs as the invoking user,
; and machine-scoped operations are performed later by the approved operation broker.
;
; Build:
;   cargo build --release --target x86_64-pc-windows-msvc
;   dotnet build desktop/TaxPatcher.Desktop -c Release -r win-x64
;   stage the published files into installer/staging, then:
;   makensis installer/TaxPatcher.nsi

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

Unicode true
Name "TaxPatcher"
OutFile "..\installer\out\TaxPatcher_Setup.exe"
InstallDir "$PROGRAMFILES64\TaxPatcher"
InstallDirRegKey HKLM "Software\TaxPatcher" "InstallDir"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "1.0.0.0"
VIAddVersionKey "ProductName" "TaxPatcher"
VIAddVersionKey "ProductVersion" "1.0.0 Genesis"
VIAddVersionKey "CompanyName" "TaxPatcher contributors"
VIAddVersionKey "LegalCopyright" "Apache License 2.0"
VIAddVersionKey "FileDescription" "Hardware-adaptive gaming optimization engine"
VIAddVersionKey "FileVersion" "1.0.0.0"

; Branding icons. The multi-resolution taxpatcher.ico is produced from assets/logo.svg by the
; asset pipeline; until that file is generated the compiler falls back to the NSIS default icon.
; Uncomment both lines once assets/taxpatcher.ico exists.
; !define MUI_ICON "..\assets\taxpatcher.ico"
; !define MUI_UNICON "..\assets\taxpatcher.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "TaxPatcher 1.0.0 — Genesis"
!define MUI_WELCOMEPAGE_TEXT "Built for the hardware you have.$\r$\n$\r$\nTaxPatcher adapts supported game settings to this computer, measures the result and keeps only what is verified to help. Every change is reversible. It never connects to a network, and it never modifies game executables."
!define MUI_FINISHPAGE_TITLE "TaxPatcher is installed"
!define MUI_FINISHPAGE_TEXT "TaxPatcher runs as the user who starts it. Only operations Windows requires elevation for are performed by the approved bridge, and only after you approve the specific change."

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Var /GLOBAL CoreAvailable

Section "TaxPatcher application" SEC_APP
  SectionIn RO
  SetOutPath "$INSTDIR"
  File /r "staging\*.*"

  WriteRegStr HKLM "Software\TaxPatcher" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "Software\TaxPatcher" "Version" "1.0.0"
  WriteRegStr HKLM "Software\TaxPatcher" "Release" "Genesis"
  WriteRegDWORD HKLM "Software\TaxPatcher" "PrivilegeModel" 0   ; asInvoker, broker for machine scope

  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaxPatcher" "DisplayName" "TaxPatcher"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaxPatcher" "DisplayVersion" "1.0.0"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaxPatcher" "Publisher" "TaxPatcher contributors"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaxPatcher" "DisplayIcon" "$INSTDIR\TaxPatcher.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaxPatcher" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaxPatcher" "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaxPatcher" "NoRepair" 1

  WriteUninstaller "$INSTDIR\Uninstall.exe"
SectionEnd

Section "Desktop shortcut" SEC_DESKTOP
  CreateShortcut "$DESKTOP\TaxPatcher.lnk" "$INSTDIR\TaxPatcher.exe" "" "$INSTDIR\TaxPatcher.exe" 0
SectionEnd

Section "Start menu entries" SEC_STARTMENU
  CreateDirectory "$SMPROGRAMS\TaxPatcher"
  CreateShortcut "$SMPROGRAMS\TaxPatcher\TaxPatcher.lnk" "$INSTDIR\TaxPatcher.exe" "" "$INSTDIR\TaxPatcher.exe" 0
  CreateShortcut "$SMPROGRAMS\TaxPatcher\Uninstall TaxPatcher.lnk" "$INSTDIR\Uninstall.exe"
SectionEnd

Section ".taxpatch file association" SEC_ASSOC
  WriteRegStr HKCR ".taxpatch" "" "TaxPatcher.Package"
  WriteRegStr HKCR "TaxPatcher.Package" "" "TaxPatcher optimization package"
  WriteRegStr HKCR "TaxPatcher.Package\DefaultIcon" "" "$INSTDIR\TaxPatcher.exe,0"
  ; Assoc action only opens the package for review: nothing is applied by opening a file.
  WriteRegStr HKCR "TaxPatcher.Package\shell\open" "" "Review in TaxPatcher"
  WriteRegStr HKCR "TaxPatcher.Package\shell\open\command" "" '"$INSTDIR\TaxPatcher.exe" "--review-package" "%1"'
  WriteRegStr HKCR "TaxPatcher.Package\FriendlyTypeName" "" "TaxPatcher optimization package"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd

Section "Start with Windows (optional)" SEC_STARTUP
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TaxPatcherAgent" '"$INSTDIR\taxpatcher-agent.exe" --background'
SectionEnd

Section /o "Start with Windows (disabled)" SEC_NOSTARTUP
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TaxPatcherAgent"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_APP} "The application, the native core and the bundled offline compatibility database."
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_DESKTOP} "A shortcut on the desktop."
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_STARTMENU} "Start menu entries, including the uninstaller."
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_ASSOC} "Opening a .taxpatch package with TaxPatcher, for review only."
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_STARTUP} "Start TaxPatcher's lightweight background component at sign-in for this user. You can turn this off here or in Settings."
  !insertmacro MUI_DESCRIPTION_TEXT ${SEC_NOSTARTUP} "Do not start with Windows."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  ; Restoring settings is offered first, while the core is still present.
  IfFileExists "$INSTDIR\taxpatch.exe" 0 no_restore
    MessageBox MB_YESNO|MB_ICONQUESTION \
      "Restore every game and Windows setting TaxPatcher recorded in its transaction journals before removing the application?$\r$\n$\r$\nOnly files unchanged since TaxPatcher wrote them are restored; anything edited afterwards is left alone and reported." \
      IDNO no_restore
    ExecWait '"$INSTDIR\taxpatch.exe" restore --all --root "$LOCALAPPDATA\TaxPatcher"' $0
  no_restore:

  MessageBox MB_YESNO|MB_ICONQUESTION \
    "Keep local history, saved patches and backups in %LOCALAPPDATA%\TaxPatcher?$\r$\n$\r$\nChoose No to delete them permanently." \
    IDYES keep_data
    RMDir /r "$LOCALAPPDATA\TaxPatcher"
  keep_data:

  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TaxPatcher"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TaxPatcherAgent"
  DeleteRegKey HKCR "TaxPatcher.Package"
  DeleteRegKey HKCR ".taxpatch"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\TaxPatcher"
  DeleteRegKey HKLM "Software\TaxPatcher"

  Delete "$DESKTOP\TaxPatcher.lnk"
  Delete "$SMPROGRAMS\TaxPatcher\TaxPatcher.lnk"
  Delete "$SMPROGRAMS\TaxPatcher\Uninstall TaxPatcher.lnk"
  RMDir "$SMPROGRAMS\TaxPatcher"

  RMDir /r "$INSTDIR"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd
