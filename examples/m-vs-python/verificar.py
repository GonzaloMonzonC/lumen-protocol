#!/usr/bin/env python3
"""Motor de admision en M (MVM) vs Python — verifica que dan EXACTAMENTE lo mismo.

## Que hace

Genera N casos con la misma formula en los dos lenguajes, decide cada uno con
las mismas 15 reglas priorizadas, y compara caso por caso: puntuacion, regla
que disparo y resultado. Si hay una sola divergencia, falla.

La huella (`sum(puntuacion * (id+1))`) es un unico numero que resume el
resultado completo: si coincide, los dos motores hicieron lo mismo.

## Uso

    # Localizar la DLL. Por defecto la de produccion del repo; se puede
    # sobreescribir con LUMEN_MLIGHT_LIB.
    python verificar.py 200

    # Requiere lumen_mlight importable (el wrapper del MCP server de PDB):
    #   implementations/mcp-servers/pdb/lumen_mlight.py

## Salida esperada

    n = 200
    casos en M: 200
    divergencias: 0
    huella python: 385154
    huella M     : 385154
    IDENTICOS: SI

Si `divergencias` no es 0, el experimento NO vale y la comparacion de tamano
o velocidad tampoco: primero hay que hacer que los dos den lo mismo.
"""
import os
import sys
from pathlib import Path

# ── Rutas: relativas a este fichero, no a la maquina de quien lo escribio ──
AQUI = Path(__file__).resolve().parent
REPO = AQUI.parent.parent
sys.path.insert(0, str(REPO / "implementations" / "mcp-servers" / "pdb"))
sys.path.insert(0, str(AQUI))

# La DLL: respeta LUMEN_MLIGHT_LIB si esta puesto (util para comparar builds).
if "LUMEN_MLIGHT_LIB" not in os.environ:
    cand = REPO / "implementations" / "rust" / "lumen-m-light" / "target" / "release" / "lumen_mlight.dll"
    if cand.exists():
        os.environ["LUMEN_MLIGHT_LIB"] = str(cand)

import lumen_mlight as L  # noqa: E402
from admission import generar, decidir, reglas  # noqa: E402

N = int(sys.argv[1]) if len(sys.argv) > 1 else 200

# El motor M devuelve el resultado como entero; Python usa un Enum.
MAPA = {1: "aprobar", 2: "denegar", 3: "revisar"}

src = (AQUI / "ADMISION.m").read_text(encoding="utf-8")
r = L.execute(
    source=f'S ^PARAM("n")={N} D MAIN^ADMISION',
    gas_limit=200_000_000,
    routines={"ADMISION": src},
)

# ── Leer lo que escribio el motor M ──
decs = {}
for x in (r.get("globals") or []):
    if x["ns"] == "DEC" and len(x["subs"]) >= 2:
        decs.setdefault(str(float(x["subs"][0])), {})[x["subs"][1]] = x["value"]

# ── Comparar caso por caso ──
tabla = reglas()
malos = 0
huella_py = 0
for c in generar(N):
    d = decidir(c, tabla)
    huella_py += d.puntuacion * (c.id + 1)
    m = decs.get(str(float(c.id)), {})
    mp = int(m.get("puntuacion", -1))
    mr = m.get("regla")
    mres = int(m.get("resultado", -1))
    if mp != d.puntuacion or mr != d.regla or MAPA.get(mres) != d.resultado.value:
        malos += 1
        if malos <= 5:
            print(
                f"  DIVERGE id={c.id}: py=({d.puntuacion},{d.regla},{d.resultado.value}) "
                f"m=({mp},{mr},{MAPA.get(mres)})"
            )

huella_m = sum(int(decs.get(str(float(i)), {}).get("puntuacion", 0)) * (i + 1) for i in range(N))

print(f"\nn = {N}")
print(f"casos en M: {len(decs)}")
print(f"divergencias: {malos}")
print(f"huella python: {huella_py}")
print(f"huella M     : {huella_m}")
print(f"IDENTICOS: {'SI' if malos == 0 and huella_py == huella_m else 'NO'}")
print(f"error M: {str(r.get('error'))[:100]}")

sys.exit(0 if (malos == 0 and huella_py == huella_m) else 1)
