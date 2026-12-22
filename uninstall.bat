@echo off
rem Removes Yank. Clips and screenshots are never touched.
setlocal
title Yank - Uninstall

set "DEST=%LOCALAPPDATA%\Programs\Yank"
set "LINK=%APPDATA%\Microsoft\Windows\Start Menu\Programs\Yank.lnk"
set "APPKEY=HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Yank"
set "RUNKEY=HKCU\Software\Microsoft\Windows\CurrentVersion\Run"

if not exist "%DEST%\yank.exe" (
    echo Yank isn't installed.
    echo.
    pause
    exit /b 0
)

echo This removes Yank from "%DEST%".
echo Your clips and screenshots stay.
echo.
set "SURE="
set /p "SURE=Uninstall Yank? [y/N] "
if /i not "%SURE%"=="y" exit /b 0
set "SETTINGS="
set /p "SETTINGS=Delete your settings (yank.toml) too? [y/N] "

echo Closing Yank if it's running...
start "" /wait "%DEST%\yank.exe" --quit
if errorlevel 1 (
    taskkill /f /im yank.exe >nul 2>&1
    taskkill /f /im yank-settings.exe >nul 2>&1
    ping -n 2 127.0.0.1 >nul
)

cd /d "%TEMP%"
del /q "%DEST%\yank.exe" 2>nul
if exist "%DEST%\yank.exe" (
    echo.
    echo ERROR: Yank is still running. If it runs as administrator, quit it from the
    echo tray icon and run this again. Nothing was removed.
    echo.
    pause
    exit /b 1
)
del /q "%DEST%\yank-settings.exe" "%DEST%\yank.log" "%DEST%\yank.toml.new" 2>nul
if /i "%SETTINGS%"=="y" del /q "%DEST%\yank.toml" "%DEST%\yank.old.toml" 2>nul

rem Start with Windows, the list of apps, the Start menu.
reg delete "%RUNKEY%" /v Yank /f >nul 2>&1
reg delete "%APPKEY%" /f >nul 2>&1
if exist "%LINK%" del "%LINK%"

echo.
echo Yank is uninstalled.
if exist "%DEST%\yank.toml" echo Your settings are still in "%DEST%".
echo.
pause

rem This may be the installed copy, so it goes last, all in one line: cmd
rem can't read another line after that. rmdir only removes an empty folder.
del /q "%DEST%\uninstall.bat" 2>nul & rmdir "%DEST%" 2>nul & exit /b 0
