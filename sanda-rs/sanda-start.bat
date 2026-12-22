@echo off
chcp 65001 >nul
cd /d "%~dp0"
set EXE=target\release\sanda.exe
rem Already running: just open it. A running exe cannot be rebuilt.
if not exist %EXE% goto build
%EXE% status >nul 2>nul
if errorlevel 1 goto build
%EXE% start %*
exit /b 0

:build
where cargo >nul 2>nul
if errorlevel 1 (
  echo Rust is required. Install it from https://rustup.rs and run this file again.
  pause
  exit /b 1
)
echo Building... the first time takes a few minutes.
cargo build --release
if errorlevel 1 (
  pause
  exit /b 1
)
%EXE% start %*
if errorlevel 1 (
  pause
  exit /b 1
)
