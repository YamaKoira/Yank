@echo off
cargo build --release
if errorlevel 1 (
    echo.
    echo Build failed.
    pause
    exit /b 1
)
echo.
echo Built target\release\yank.exe and yank-settings.exe (keep them together)
pause
