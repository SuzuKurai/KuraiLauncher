@echo off
rem Doble clic para abrir el menu de prueba (evita el bloqueo de ExecutionPolicy)
cd /d "%~dp0"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0dev_test.ps1"
pause
