Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "FileFunc.nsh"

!ifndef APP_VERSION
!define APP_VERSION "0.1.0"
!endif
!ifndef APP_EXE
!define APP_EXE "../target/x86_64-pc-windows-msvc/release/rp-capital.exe"
!endif
!ifndef OUTPUT_FILE
!define OUTPUT_FILE "../dist/RP-Capital-${APP_VERSION}-Setup-x64.exe"
!endif

Name "RP Capital"
OutFile "${OUTPUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\RPCapital"
InstallDirRegKey HKCU "Software\RPCapital" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show
VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName" "RP Capital"
VIAddVersionKey "LegalCopyright" ""
VIAddVersionKey "FileDescription" "RP Capital Setup"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"

!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "Установка оверлея RP Capital.$\r$\n$\r$\nF5 — мини-панель, F6 — аналитика. Клавиши можно изменить в настройках.$\r$\n$\r$\nПеред обновлением закройте оверлей через его настройки."
!define MUI_FINISHPAGE_RUN "$INSTDIR\rp-capital.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Запустить RP Capital"
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\README.txt"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Открыть инструкцию"
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "English"

!macro CheckRunning
    System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Local\RPCapitalOverlay") p .r0'
    ${If} $0 != 0
        System::Call 'kernel32::CloseHandle(p r0)'
        MessageBox MB_OK|MB_ICONEXCLAMATION "RP Capital работает. Закройте оверлей через Настройки → Выйти из оверлея и повторите установку или удаление."
        Abort
    ${EndIf}
!macroend

Function .onInit
    ${IfNot} ${RunningX64}
        MessageBox MB_OK|MB_ICONSTOP "Для RP Capital требуется 64-разрядная Windows."
        Abort
    ${EndIf}
    ${IfNot} ${AtLeastWin10}
        MessageBox MB_OK|MB_ICONSTOP "Для RP Capital требуется Windows 10 или новее."
        Abort
    ${EndIf}
    SetShellVarContext current
    SetRegView 64
    !insertmacro CheckRunning
FunctionEnd

Section "RP Capital" SEC_MAIN
    SectionIn RO
    !insertmacro CheckRunning
    SetOutPath "$INSTDIR"
    ClearErrors
    File /oname=rp-capital.exe "${APP_EXE}"
    File /oname=README.txt "README.txt"
    IfErrors 0 +3
        MessageBox MB_OK|MB_ICONSTOP "Не удалось записать файлы. Закройте RP Capital и проверьте доступ к папке установки."
        Abort
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    CreateDirectory "$SMPROGRAMS\RP Capital"
    CreateShortcut "$SMPROGRAMS\RP Capital\RP Capital.lnk" "$INSTDIR\rp-capital.exe"
    CreateShortcut "$SMPROGRAMS\RP Capital\Удалить RP Capital.lnk" "$INSTDIR\Uninstall.exe"
    CreateShortcut "$DESKTOP\RP Capital.lnk" "$INSTDIR\rp-capital.exe"
    WriteRegStr HKCU "Software\RPCapital" "InstallDir" "$INSTDIR"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "DisplayName" "RP Capital"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "DisplayVersion" "${APP_VERSION}"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "DisplayIcon" "$INSTDIR\rp-capital.exe"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "QuietUninstallString" '$\"$INSTDIR\Uninstall.exe$\" /S'
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "NoModify" 1
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "NoRepair" 1
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital" "EstimatedSize" $0
SectionEnd

Function un.onInit
    SetShellVarContext current
    SetRegView 64
    !insertmacro CheckRunning
FunctionEnd

Section "Uninstall"
    !insertmacro CheckRunning
    Delete "$INSTDIR\rp-capital.exe"
    Delete "$INSTDIR\README.txt"
    Delete "$INSTDIR\Uninstall.exe"
    RMDir "$INSTDIR"
    Delete "$SMPROGRAMS\RP Capital\RP Capital.lnk"
    Delete "$SMPROGRAMS\RP Capital\Удалить RP Capital.lnk"
    RMDir "$SMPROGRAMS\RP Capital"
    Delete "$DESKTOP\RP Capital.lnk"
    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\RPCapital"
    DeleteRegKey HKCU "Software\RPCapital"
    # Deliberately preserve %APPDATA%\RPCapital (journal, settings and screenshots).
SectionEnd
