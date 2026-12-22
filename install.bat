@echo off
rem Installs Yank for you only, or updates it. No administrator needed.
rem Your settings (yank.toml) stay.
setlocal
title Yank - Install
cd /d "%~dp0"

set "DEST=%LOCALAPPDATA%\Programs\Yank"
set "LINK=%APPDATA%\Microsoft\Windows\Start Menu\Programs\Yank.lnk"
set "APPKEY=HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Yank"

rem Ready-made exes next to this file, or build them.
set "SRC=%~dp0"
if exist "%SRC%yank.exe" goto have_exes
set "SRC=%~dp0target\release\"

where cargo >nul 2>&1
if errorlevel 1 (
    echo ERROR: Cargo was not found. Install Rust from https://rustup.rs/
    goto failed
)

rem A Yank that runs from target\release keeps its exe locked, so nothing can
rem be built over it. An installed one keeps recording during the build.
if not exist "%SRC%yank.exe" goto build
2>nul (>>"%SRC%yank.exe" call )
if errorlevel 1 call :close_old

:build
echo Building Yank...
cargo build --release
if errorlevel 1 (
    echo.
    echo BUILD FAILED. Nothing was installed.
    goto failed
)

:have_exes
if not exist "%SRC%yank.exe" goto incomplete
if not exist "%SRC%yank-settings.exe" goto incomplete

rem Like Quit in the tray: a clip that's being saved is finished first.
echo Closing Yank if it's running...
start "" /wait "%SRC%yank.exe" --quit
call :is_running
if errorlevel 1 goto closed
taskkill /f /im yank.exe >nul 2>&1
taskkill /f /im yank-settings.exe >nul 2>&1
call :pause_a_bit
call :is_running
if errorlevel 1 goto closed
echo.
echo ERROR: Yank couldn't be closed. If it runs as administrator, quit it from the
echo tray icon and run this again. Nothing was changed.
goto failed

:closed
if not exist "%DEST%" mkdir "%DEST%"
copy /y "%SRC%yank.exe" "%DEST%\yank.exe" >nul
if errorlevel 1 goto copy_failed
copy /y "%SRC%yank-settings.exe" "%DEST%\yank-settings.exe" >nul
if errorlevel 1 goto copy_failed
copy /y "uninstall.bat" "%DEST%\uninstall.bat" >nul

rem First install: bring the settings from the copy you used until now.
if exist "%DEST%\yank.toml" goto settings_done
if not exist "%SRC%yank.toml" goto settings_done
copy /y "%SRC%yank.toml" "%DEST%\yank.toml" >nul
echo Your settings were copied from "%SRC%yank.toml".
:settings_done

start "" /wait "%DEST%\yank.exe" --shortcut "%LINK%"
if errorlevel 1 echo NOTE: Couldn't make the Start menu shortcut.

rem So it's in Windows' own list of apps, with a working Uninstall.
reg add "%APPKEY%" /v DisplayName /d "Yank" /f >nul
reg add "%APPKEY%" /v DisplayIcon /d "%DEST%\yank.exe" /f >nul
reg add "%APPKEY%" /v InstallLocation /d "%DEST%" /f >nul
reg add "%APPKEY%" /v UninstallString /d "\"%DEST%\uninstall.bat\"" /f >nul
reg add "%APPKEY%" /v NoModify /t REG_DWORD /d 1 /f >nul
reg add "%APPKEY%" /v NoRepair /t REG_DWORD /d 1 /f >nul

start "" /d "%DEST%" "%DEST%\yank.exe"

echo.
echo Yank is installed in "%DEST%"
echo and running in the tray. Its yank.toml is there too.
echo.
pause
exit /b 0

:incomplete
echo ERROR: yank.exe and yank-settings.exe have to be together in "%SRC%".
goto failed

:copy_failed
echo.
echo ERROR: Couldn't write to "%DEST%".

:failed
echo.
pause
exit /b 1

rem --- helpers ---------------------------------------------------------------

rem errorlevel 0 = Yank or its settings window is running
:is_running
tasklist /nh /fi "imagename eq yank.exe" 2>nul | "%SystemRoot%\System32\find.exe" /i "yank.exe" >nul
if not errorlevel 1 exit /b 0
tasklist /nh /fi "imagename eq yank-settings.exe" 2>nul | "%SystemRoot%\System32\find.exe" /i "yank-settings.exe" >nul
exit /b %errorlevel%

:pause_a_bit
ping -n 2 127.0.0.1 >nul
exit /b 0

rem Close the copy in target\release before there's a new exe that can ask it.
:close_old
echo Closing the Yank that runs from target\release...
taskkill /im yank.exe >nul 2>&1
taskkill /im yank-settings.exe >nul 2>&1
for /l %%i in (1,1,10) do (
    call :is_running
    if errorlevel 1 exit /b 0
    call :pause_a_bit
)
taskkill /f /im yank.exe >nul 2>&1
taskkill /f /im yank-settings.exe >nul 2>&1
call :pause_a_bit
exit /b 0
