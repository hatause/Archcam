Unicode true
RequestExecutionLevel user
Name "Айтутор"
OutFile "Aitutor-Setup.exe"
InstallDir "$LOCALAPPDATA\Aitutor"
SetCompressor zlib
!include "MUI2.nsh"
!define MUI_FINISHPAGE_RUN "$INSTDIR\launch.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Открыть Айтутор"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_LANGUAGE "Russian"
Section "Айтутор"
 SetOutPath "$INSTDIR"
 File "..\target\debug\server.exe"
 File "..\target\debug\launch.exe"
 File "..\target\debug\desktop.exe"
 File "..\target\debug\camera.exe"
 File "..\target\debug\aitutor-bot.exe"
 File ".local\onnxruntime.dll"
 File /oname=ORT-LICENSE.txt ".local\ortpkg\onnxruntime\LICENSE"
 File ".local\ffmpeg.exe"
 File ".local\srca\CameraServer\Server\YOLOv11\yolo11n.onnx"
 File "..\telegram\example.xlsx"
 File "..\README.md"
 SetOutPath "$INSTDIR\pgsql"
 File /r ".local\pgsql\*.*"
 SetOutPath "$INSTDIR"
 IfSilent done
 CreateShortcut "$DESKTOP\Айтутор.lnk" "$INSTDIR\launch.exe"
 CreateShortcut "$SMPROGRAMS\Айтутор.lnk" "$INSTDIR\launch.exe"
 done:
SectionEnd
