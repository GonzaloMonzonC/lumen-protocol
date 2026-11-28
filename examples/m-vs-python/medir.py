#!/usr/bin/env python3
"""Tamano y tiempos: motor de admision en Python vs en M (MVM).

## Uso

    python medir.py

## Aviso sobre los tiempos

Mide el PROCESO COMPLETO (arranque incluido: cargar la DLL, inicializar el
motor). A n pequeno domina el arranque, no la carga de trabajo. Para ver el
coste real de la logica, usar n grande y comparar la TENDENCIA, no el valor
absoluto de una fila aislada.

Los numeros absolutos dependen de la maquina y de su carga. La relacion entre
columnas es lo que se sostiene.
"""
import os
import subprocess
import sys
import time
from pathlib import Path

AQUI = Path(__file__).resolve().parent
REPO = AQUI.parent.parent


def loc(path: Path, comentario: str) -> int:
    """Lineas de codigo: sin comentarios, sin lineas vacias, sin docstrings."""
    n = 0
    en_doc = False
    for linea in path.read_text(encoding="utf-8").splitlines():
        s = linea.strip()
        if not s:
            continue
        if s.startswith('"""') or s.startswith("'''"):
            # docstring de una linea o apertura/cierre
            if s.count('"""') == 1 or s.count("'''") == 1:
                en_doc = not en_doc
            continue
        if en_doc:
            continue
        if s.startswith(comentario):
            continue
        n += 1
    return n


def main():
    py_loc = loc(AQUI / "admission.py", "#")
    m_loc = loc(AQUI / "ADMISION.m", ";")

    imports = [
        l for l in (AQUI / "admission.py").read_text(encoding="utf-8").splitlines()
        if l.startswith(("import ", "from "))
    ]

    print("=" * 66)
    print("Motor de admision (15 reglas, casos crecientes)")
    print("=" * 66)
    print(f"\n{'':34} {'Python':>10} {'M (MVM)':>10}")
    print("-" * 66)
    print(f"{'Lineas de codigo':34} {py_loc:>10} {m_loc:>10}")
    print(f"{'Ficheros':34} {1:>10} {1:>10}")
    print(f"{'Dependencias externas':34} {'stdlib':>10} {'0':>10}")
    print(f"{'  -> imports':34} {len(imports):>10} {0:>10}")

    print(f"\n{'Proceso completo':34} {'Python':>10} {'M (MVM)':>10}")
    print("-" * 66)
    for n in (200, 2000, 20000):
        t0 = time.perf_counter()
        subprocess.run([sys.executable, str(AQUI / "admission.py"), str(n)],
                       capture_output=True, timeout=600)
        py_ms = (time.perf_counter() - t0) * 1000

        t0 = time.perf_counter()
        # OJO: se mide SOLO el motor M. `verificar.py` no sirve aqui porque
        # tambien ejecuta la implementacion Python entera para comparar, y ese
        # tiempo se sumaria a la columna M. `perf_m.py` solo arranca el motor.
        subprocess.run([sys.executable, str(AQUI / "perf_m.py"), str(n)],
                       capture_output=True, timeout=600)
        m_ms = (time.perf_counter() - t0) * 1000

        ratio = m_ms / py_ms if py_ms else 0
        print(f"{'n=' + str(n):34} {py_ms:>9.0f}ms {m_ms:>9.0f}ms   ({ratio:.1f}x)")

    print("\nNota: incluye arranque de proceso. A n=200 domina el arranque.")


if __name__ == "__main__":
    main()
