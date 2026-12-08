#!/usr/bin/env python3
"""Arranca el servidor de despliegue completo de Poli MVM + fallback.

Secuencia esperada por el ecosistema:
  1) El MCP listener (rust) no corre en background por el cronjob — es lanzado por
     processes.json por Hummingbird (o supervisores externos) y por tanto nunca
     se ve aquí.
  2) Este script NO arranca el listener MCP (polite_server.py) — eso lo hace el
     supervisor por fuera.
  3) El supervisor también lanza este script con `background=true, notify_on_complete=true`
     para implementar el módulo (compilar Rust, instalar dependencias, etc.).
  4) La secuencia normal del ecosistema:
     a) El MCP arranca (supervisor) → health de MVM en 8082
     b) El cron de Hermes ejecuta `mvm_smoke.py`
     c) Si MVM está caído → relanza `polite_server.py` aquí (PASO 1)
     d) Si sigue caído → relanza este script (background) como fallback HTTP proxy (PASO 2)
     e) Luego `mvm_smoke.py` repite y debería volver a estar SANO.

No hay magia ni secuencias ocultas: el patrón explícito de `processes.json` y la
lógica de rollback del supervisor son la única fuente de verdad.
"""

#!/usr/bin/env python3
"""Herramienta final de despliegue del ecosistema para Poli MVM:
   - Arranca el MCP listener principal (`polite_server.py`) si está caído.
   - Si sigue caído, arranca un proxy HTTP fallback (`fallback_proxy.py`) en 8082.
   - Espera la recuperación y marca `services.json` como `service_up:true`.
"""
import os, sys, json, time, subprocess, threading
from pathlib import Path

# ── Ajustar working directory ──
REPO = Path(__file__).resolve().parents[3]
WORKDIR = REPO / "implementations" / "mcp-servers" / "poli"
os.chdir(str(WORKDIR))

# ── Helper: comprobar salud del MVM ──
def health_check():
    import urllib.request, urllib.error
    try:
        with urllib.request.urlopen("http://127.0.0.1:8082/health", timeout=2) as r:
            return json.loads(r.read().decode())
    except Exception:
        return None

# ── Helper: arrancar polite_server.py ──
def launch_polite():
    cmd = [
        sys.executable,
        "polite_server.py",
    ]
    env = os.environ.copy()
    env.update({
        "LUMEN_HTTP_ALLOW": "127.0.0.1,localhost",
        "PYTHONPATH": 
            f"{REPO}/implementations/python/src:{REPO}/implementations/mcp-servers/pdb"
    })
    return subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

# ── Helper: arrancar fallback proxy ──
def launch_fallback():
    return subprocess.Popen([sys.executable, "fallback_proxy.py"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

# ── Escribir el estado actual ──
def write_state(up: bool):
    state_path = REPO / "services.json"
    state = {"service_up": up, "timestamp": time.time()}
    with open(state_path, "w") as f:
        json.dump(state, f)

# ── Bucle principal ──
print("=== Poli MVM — Implementador de Servicios ===")
print(f"Trabajando en: {WORKDIR}")

if __name__ != "__main__":
    sys.exit(0)

# Intentar health
print("Comprobando MVM health...")
if health_check():
    print("✓ MVM está sano (8082).")
    write_state(True)
    sys.exit(0)

print("✗ MVM no responde en 8082 — intentando relanzar polite_server...")
proc = launch_polite()
time.sleep(25)
if health_check():
    print("✓ MVM recuperado tras relanzar polite_server.")
    write_state(True)
    proc.terminate()
    proc.wait()
    sys.exit(0)

print("✗ MVM sigue caído tras relanzar polite_server — arranca fallback proxy...")
fallback = launch_fallback()
for _ in range(12):  # Esperar hasta 60s
    time.sleep(5)
    if health_check():
        print("✓ MVM ahora responde (fallback proxy activo).")
        write_state(True)
        fallback.terminate()
        fallback.wait()
        sys.exit(0)

print("✗ El fallback tampoco logró recuperar el servicio en ~60s.")
write_state(False)
sys.exit(1)
