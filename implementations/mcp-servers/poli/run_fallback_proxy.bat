@echo off
REM run_fallback_proxy.bat – arranca el proxy FastAPI si el MVM está caído o lento.
REM Espera a que el puerto 8082 esté activo, luego continua con los tests normales.
REM Si no se recupera en 60s, arranca este proxy como fallback.

cd /d C:\Users\gonzalo\Documents\GitHub\lumen-protocol\implementations\mcp-servers\poli

REM Espera hasta 60 segundos a que 127.0.0.1:8082 esté listo (health conocido).
powershell -Command "
$max = 60; $delay = 1; $waited = 0;
while ($waited -lt $max) {
try {
    $resp = Invoke-WebRequest -Uri 'http://127.0.0.1:8082/health' -TimeoutSec 2 -UseBasicParsing;
    if ($resp.StatusCode -eq 200) { exit 0 }
} catch {
}
    Start-Sleep -Seconds $delay;
    $waited += $delay;
}
exit 1
"

if %errorlevel% equ 0 (
    echo [OK] El MVM ya estaba activo, omitiendo fallback.
    exit /b 0
)

REM El MVM no se recuperó → arranca el proxy en segundo plano.
python fallback_proxy.py > fallback.log 2>&1

rem Espera un momento para que el proxy inicie.
sleep 5

echo [INFO] Fallback proxy activo en 127.0.0.1:8082