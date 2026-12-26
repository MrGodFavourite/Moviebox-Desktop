@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0moviebox-desktop.ps1" %*
exit /b %ERRORLEVEL%
