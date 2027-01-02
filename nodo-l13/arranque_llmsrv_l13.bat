@echo off
REM lumen-llmsrv (L13): gateway LLM OpenAI-compatible en 8142 (antes en el Asus).
REM Comprueba el puerto y solo arranca si no esta escuchando.
netstat -ano | findstr /R /C:":8142 .*LISTENING" >nul 2>&1
if errorlevel 1 powershell -NoProfile -Command "Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = 'C:\LUMEN\lumen-mvm.exe -p C:\LUMEN\llmsrv\llm.lmdb -r C:\LUMEN\llmsrv\rutinas --serve --port 8142 --bind 127.0.0.1' }"
