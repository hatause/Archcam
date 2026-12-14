@echo off
cd /d "%~dp0"
if exist "%~dp0Aitutor.exe" (
    start "" "%~dp0Aitutor.exe"
    exit /b
)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0start.ps1" all
if errorlevel 1 pause
