@echo off
setlocal enabledelayedexpansion

REM ======================================================================
REM Lanza el servidor poli_server.py como un proceso en segundo plano para el cron job.
REM Basado en el patrón del cron del ecosistema (processes.json de Hummingbird).
REM Debe sobrevivir al controlador del trabajo/cron del sistema.
REM ======================================================================

cd /d C:\Users\gonzalo\Documents\GitHub\lumen-protocol\implementations\mcp-servers\poli

REM ===== Configurar entorno =====
set LUMEN_HTTP_ALLOW=127.0.0.1,localhost

REM ===== Asegurarse de que existen las DLLs binarias =====
if not exist "%~dp0\polite_server.dll" (
    echo ERROR: %~dp0\polite_server.dll no encontrado
    exit /b 1
)

REM ===== Guardar el PID =====
set POLI_PID_FILE=%USERPROFILE%\AppData\Local\hermes\polite_server.pid

REM ===== Lanzar proceso (sin detener el controlador del trabajo) =====
"%USERPROFILE%\AppData\Roaming\uv\python\cpython-3.11-windows-x86_64-none\python.exe" poli_server.py

if errorlevel 1 (
    echo ERROR: el servidor poli_server.py falló al arrancar
    exit /b 1
)