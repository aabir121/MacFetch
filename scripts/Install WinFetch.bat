@echo off
setlocal enabledelayedexpansion
title WinFetch Installer (App + Browser Bridge)

set "SCRIPT_DIR=%~dp0"
set "INSTALL_DIR=%LOCALAPPDATA%\WinFetch"
set "EXT_DEST=%INSTALL_DIR%\Extension"
set "HOST_DEST=%INSTALL_DIR%\winfetch-native-host.exe"
set "MANIFEST_PATH=%INSTALL_DIR%\com.macfetch.native.json"

echo ============================================
echo   WinFetch Installer (App + Browser Bridge)
echo ============================================
echo.

if not exist "%INSTALL_DIR%" mkdir "%INSTALL_DIR%"

REM 1. Copy Extension folder
echo [1/3] Installing Extension files...
if exist "%SCRIPT_DIR%Extension" (
  rmdir /s /q "%EXT_DEST%" 2>nul
  xcopy /E /I /Y "%SCRIPT_DIR%Extension" "%EXT_DEST%" >nul
) else if exist "%SCRIPT_DIR%..\Extension" (
  rmdir /s /q "%EXT_DEST%" 2>nul
  xcopy /E /I /Y "%SCRIPT_DIR%..\Extension" "%EXT_DEST%" >nul
)

REM 2. Copy WinFetch & native host if present next to this script
echo [2/3] Installing Native Messaging host...
if exist "%SCRIPT_DIR%winfetch-native-host.exe" (
  copy /Y "%SCRIPT_DIR%winfetch-native-host.exe" "%HOST_DEST%" >nul
)
if exist "%SCRIPT_DIR%WinFetch.exe" (
  copy /Y "%SCRIPT_DIR%WinFetch.exe" "%INSTALL_DIR%\WinFetch.exe" >nul
)

set "ESCAPED_HOST=%HOST_DEST:\=\\%"
call :write_manifest ""

REM Register for Chrome, Edge, and Brave
reg add "HKCU\Software\Google\Chrome\NativeMessagingHosts\com.macfetch.native" /ve /t REG_SZ /d "%MANIFEST_PATH%" /f >nul
reg add "HKCU\Software\Microsoft\Edge\NativeMessagingHosts\com.macfetch.native" /ve /t REG_SZ /d "%MANIFEST_PATH%" /f >nul
reg add "HKCU\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\com.macfetch.native" /ve /t REG_SZ /d "%MANIFEST_PATH%" /f >nul

echo [3/3] Opening Chrome Extensions page...
echo.
echo Chrome requires one quick manual step for non-Store extensions:
echo   1. Enable "Developer mode" (top-right toggle)
echo   2. Click "Load unpacked" and select:
echo      %EXT_DEST%
echo.

start "" "chrome://extensions" 2>nul
start "" explorer "%EXT_DEST%" 2>nul

set /p "EXT_ID=Optional: Paste the Extension ID here and press Enter to finish wiring: "
if not "%EXT_ID%"=="" (
  call :write_manifest "%EXT_ID%"
  echo Updated Native Messaging manifest with Extension ID: %EXT_ID%
)

echo.
if exist "%INSTALL_DIR%\WinFetch.exe" (
  start "" "%INSTALL_DIR%\WinFetch.exe"
)
echo Done! You can close this window.
pause
exit /b 0

:write_manifest
set "ID_ARG=%~1"
(
  echo {
  echo   "name": "com.macfetch.native",
  echo   "description": "WinFetch browser Native Messaging host",
  echo   "path": "%ESCAPED_HOST%",
  echo   "type": "stdio",
  echo   "allowed_origins": [
  if not "%ID_ARG%"=="" (
    echo     "chrome-extension://%ID_ARG%/",
  )
  echo     "chrome-extension://ojlhnfdbkeokolnkbobkoigegeaiaape/"
  echo   ]
  echo }
) > "%MANIFEST_PATH%"
exit /b 0
