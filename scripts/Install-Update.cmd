@echo off
setlocal
if /i "%~1"=="--check" (
  "%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0update-portable-frontend.ps1" -CheckTarget
  exit /b
)
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0update-portable-frontend.ps1" -ConfirmTarget
if errorlevel 1 (
  echo Update did not finish. Read the error above. Keep the backup files.
) else (
  echo Ready. Open your usual Launch.exe in the MultiConsole folder.
)
pause
