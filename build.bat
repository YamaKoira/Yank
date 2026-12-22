@echo off
setlocal
title Yank - Build
cd /d "%~dp0"

where cargo >nul 2>&1
if errorlevel 1 (
    echo ERROR: Cargo was not found. Install Rust from https://rustup.rs/
    pause
    exit /b 1
)

cargo build --release
if errorlevel 1 (
    echo.
    echo BUILD FAILED. If it says "Access is denied", quit the Yank that runs from
    echo target\release first ^(tray icon ^> Quit^).
    pause
    exit /b 1
)
echo.
echo Built target\release\yank.exe and yank-settings.exe (keep them together).
echo install.bat installs or updates Yank with them.
pause
