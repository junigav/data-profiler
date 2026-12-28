@echo off
rem Build web + PC version and the distribution zip. Options: -Clean -NoBuild -Ip x.x.x.x
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0package.ps1" %*
exit /b %errorlevel%
