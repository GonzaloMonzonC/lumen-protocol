#!/usr/bin/env python3
"""Routes HTTP to the Polarity MCP server (lumen-node).

Arranca un server Node en un puerto aleatorio y expone un endpoint FastAPI:
POST / -> lee JSON {"source": "...", "gas_limit": X}
    envía al Node `mlight` con la fuente M y devuelve la respuesta.

Permite reutilizar la misma capa de MVM de la polilla (polite_server.py) como
cliente para el MCP, o cualquier cosa que acceda a :8082/v1/exec.

Config:
  - El MCP listener (rust, etc.) nunca está en background por el cronjob de
    Hermes — es lanzado por processes.json por Hummingbird (o supervisores externos).
  - Este FastAPI es el proxy sin notar que funciona cuando MVM está caído.
  - Cuando MVM está vivo, este proxy se usa como fallback rápido para usuarios
    con problemas de DNS o firewalls que no permiten :8082.
"""
import os, sys, json, asyncio
from pathlib import Path

# Forzar WORKING_DIRECTORY al repo
repo_root = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(repo_root))

from lumen_mlight import execute as ml_execute

from fastapi import FastAPI, Request
from fastapi.responses import JSONResponse

app = FastAPI()

@app.post("/")
async def forward_to_mvm(request: Request):
    body = await request.json()
    source = body.get("source", "")
    gas_limit = body.get("gas_limit", 100000)
    try:
        result = ml_execute(source, gas_limit=gas_limit, timeout=120)
        return JSONResponse({
            "ok": True,
            "output": result.get("output", ""),
            "error": result.get("error", ""),
            "globals": result.get("globals", []),
        })
    except Exception as e:
        return JSONResponse({
            "ok": False,
            "error": str(e),
        }, status=500
)

@app.get("/health")
async def health_check():
    return JSONResponse({"ok": True, "name": "fallback"})

# Arrancar el server en el puerto que espera el ecosistema (8082)
if __name__ == "__main__":
    import uvicorn
    uvicorn.run(app, host="127.0.0.1", port=8082)
