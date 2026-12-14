Unicode true
RequestExecutionLevel user
Name "archCam"
OutFile "..\archCam-Setup.exe"
InstallDir "$LOCALAPPDATA\archCam"
SetCompressor zlib
!include "MUI2.nsh"
!include "x64.nsh"
!define MUI_FINISHPAGE_RUN "$INSTDIR\archCam.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Запустить archCam"
!define MUI_FINISHPAGE_TEXT "Сайт и 15 симуляторов запускаются вместе с приложением. Для подключения Telegram откройте «Сервисы» и укажите данные своего бота."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"
Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK "Требуется Windows x64."
    Abort
  ${EndIf}
FunctionEnd
Section
 SetOutPath "$INSTDIR"
 File "..\target\debug\archCam.exe"
 File "..\application\.local\ffmpeg.exe"
 File "..\application\.local\onnxruntime.dll"
 File "..\application\.local\srca\CameraServer\Server\YOLOv11\yolo11n.onnx"
 File /oname=ORT-LICENSE.txt "..\application\.local\ortpkg\onnxruntime\LICENSE"
 File "..\application\.local\ortpkg\onnxruntime\ThirdPartyNotices.txt"
 File "..\target\installer\msvcp140.dll"
 File "..\target\installer\msvcp140_1.dll"
 File "..\target\installer\python\vcruntime140.dll"
 File "..\target\installer\python\vcruntime140_1.dll"
 SetOutPath "$INSTDIR\config"
 File "configure.py"
 SetOverwrite off
 File "..\config\sim_scenarios.yaml"
 SetOverwrite on
 SetOutPath "$INSTDIR\samples"
 File "..\samples\schedule_sample.xlsx"
 File "..\samples\schedule_broken.xlsx"
 SetOutPath "$INSTDIR\bot"
 File "..\bot\main.py"
 File "..\bot\client.py"
 File "..\bot\generated.py"
 File "..\bot\events.py"
 SetOutPath "$INSTDIR\bot\locales"
 File "..\bot\locales\ru.json"
 SetOutPath "$INSTDIR\python"
 File /r /x "__pycache__" /x ".lock" /x "bin" "..\target\installer\python\*.*"
 SetOutPath "$INSTDIR"
 nsExec::ExecToLog '"$INSTDIR\python\python.exe" -B "$INSTDIR\config\configure.py"'
 Pop $0
 StrCmp $0 "0" ok
 MessageBox MB_OK "Ошибка настройки archCam. Проверьте доступ к папке установки." /SD IDOK
 SetErrorLevel 2
 Abort
 ok:
 WriteUninstaller "$INSTDIR\Uninstall.exe"
 IfSilent done
 CreateShortcut "$DESKTOP\archCam.lnk" "$INSTDIR\archCam.exe"
 CreateShortcut "$SMPROGRAMS\archCam.lnk" "$INSTDIR\archCam.exe"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\archCam" "DisplayName" "archCam"
 WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\archCam" "UninstallString" '"$INSTDIR\Uninstall.exe"'
 done:
SectionEnd
Section "Uninstall"
 Delete "$DESKTOP\archCam.lnk"
 Delete "$SMPROGRAMS\archCam.lnk"
 DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\archCam"
 Delete "$INSTDIR\archCam.exe"
 Delete "$INSTDIR\ffmpeg.exe"
 Delete "$INSTDIR\onnxruntime.dll"
 Delete "$INSTDIR\yolo11n.onnx"
 Delete "$INSTDIR\msvcp140.dll"
 Delete "$INSTDIR\msvcp140_1.dll"
 Delete "$INSTDIR\vcruntime140.dll"
 Delete "$INSTDIR\vcruntime140_1.dll"
 Delete "$INSTDIR\config\configure.py"
 Delete "$INSTDIR\ORT-LICENSE.txt"
 Delete "$INSTDIR\ThirdPartyNotices.txt"
 RMDir /r "$INSTDIR\python"
 RMDir /r "$INSTDIR\bot"
 Delete "$INSTDIR\Uninstall.exe"
SectionEnd
