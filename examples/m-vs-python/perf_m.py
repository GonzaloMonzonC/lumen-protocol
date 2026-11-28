#!/usr/bin/env python3
"""Solo el motor M: procesa N casos y sale. Para medir, no para comparar.

Separado de `verificar.py` a proposito: aquel tambien ejecuta la implementacion
Python completa, asi que su tiempo NO es el del motor M.

## Uso

    python perf_m.py 20000
"""
import os
import sys
from pathlib import Path

AQUI = Path(__file__).resolve().parent
REPO = AQUI.parent.parent
sys.path.insert(0, str(REPO / "implementations" / "mcp-servers" / "pdb"))

if "LUMEN_MLIGHT_LIB" not in os.environ:
    cand = REPO / "implementations" / "rust" / "lumen-m-light" / "target" / "release" / "lumen_mlight.dll"
    if cand.exists():
        os.environ["LUMEN_MLIGHT_LIB"] = str(cand)

import lumen_mlight as L  # noqa: E402

N = int(sys.argv[1]) if len(sys.argv) > 1 else 200
src = (AQUI / "ADMISION.m").read_text(encoding="utf-8")

r = L.execute(
    source=f'S ^PARAM("n")={N} D MAIN^ADMISION',
    gas_limit=2_000_000_000,
    routines={"ADMISION": src},
)

casos = sum(1 for x in (r.get("globals") or [])
            if x["ns"] == "DEC" and len(x["subs"]) >= 2
            and x["subs"][1] == "puntuacion")

print(f"n={N} casos={casos} ok={r.get('ok')} error={str(r.get('error'))[:80]}")
sys.exit(0 if r.get("ok") and casos == N else 1)
