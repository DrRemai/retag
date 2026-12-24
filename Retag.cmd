@echo off
set ELECTRON_RUN_AS_NODE=
cd /d "%~dp0"
if exist "node_modules\electron\dist\electron.exe" goto run
where npm >nul 2>nul
if errorlevel 1 (
  echo Retag needs Node.js. Get it from https://nodejs.org and start this again.
  pause
  exit /b 1
)
echo Getting Retag ready. This happens only once.
call npm ci && node node_modules\electron\install.js
if errorlevel 1 (
  echo That did not work. Check the internet connection and start this again.
  pause
  exit /b 1
)
:run
start "" "node_modules\electron\dist\electron.exe" "%~dp0."
