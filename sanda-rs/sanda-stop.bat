@echo off
chcp 65001 >nul
cd /d "%~dp0"
set EXE=target\release\sanda.exe
if not exist %EXE% (
  echo Not running.
  exit /b 0
)
%EXE% stop %*
if errorlevel 1 pause
