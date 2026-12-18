Unicode True
!include "MUI2.nsh"

!ifndef VERSION
  !error "VERSION doit être définie."
!endif
!ifndef BINARY
  !error "BINARY doit désigner l'exécutable compilé."
!endif
!ifndef OUTPUT
  !error "OUTPUT doit désigner l'installateur."
!endif
!ifndef ICON
  !error "ICON doit désigner l'icône de l'application."
!endif

Name "Dofunities"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\Dofunities"
InstallDirRegKey HKCU "Software\Dofunities\WindowSwitcher" "InstallDir"
RequestExecutionLevel user
ShowInstDetails show
ShowUninstDetails show
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Dofunities"
VIAddVersionKey "FileDescription" "Installateur Dofunities"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!define MUI_ABORTWARNING
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "French"

Section "Dofunities"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  ClearErrors
  File /oname=dofunities.exe "${BINARY}"
  IfErrors 0 +3
    MessageBox MB_ICONSTOP "Impossible de copier Dofunities. Quittez l'application, y compris depuis la zone de notification, puis réessayez."
    Abort
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\Dofunities"
  CreateShortcut "$SMPROGRAMS\Dofunities\Dofunities.lnk" "$INSTDIR\dofunities.exe"
  CreateShortcut "$SMPROGRAMS\Dofunities\Désinstaller Dofunities.lnk" "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Dofunities\WindowSwitcher" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DofunitiesWindowSwitcher" "DisplayName" "Dofunities"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DofunitiesWindowSwitcher" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DofunitiesWindowSwitcher" "DisplayIcon" "$INSTDIR\dofunities.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DofunitiesWindowSwitcher" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DofunitiesWindowSwitcher" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DofunitiesWindowSwitcher" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetShellVarContext current
  ClearErrors
  Delete "$INSTDIR\dofunities.exe"
  IfErrors 0 +3
    MessageBox MB_ICONSTOP "Quittez Dofunities, y compris depuis la zone de notification, puis réessayez."
    Abort
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$SMPROGRAMS\Dofunities\Dofunities.lnk"
  Delete "$SMPROGRAMS\Dofunities\Désinstaller Dofunities.lnk"
  RMDir "$SMPROGRAMS\Dofunities"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\DofunitiesWindowSwitcher"
  DeleteRegKey HKCU "Software\Dofunities\WindowSwitcher"
SectionEnd
