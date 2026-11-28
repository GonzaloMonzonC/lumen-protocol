"""Motor de admisión con reglas priorizadas — implementación Python estándar.

Escrito como lo haría un buen programador: clases, tipos, separación limpia.
NO es un strawman. Si sale corto, es que es corto.
"""
from __future__ import annotations

import json
from dataclasses import dataclass, field
from decimal import Decimal
from enum import Enum
from pathlib import Path
from time import perf_counter
from typing import Callable

# ── Modelo ────────────────────────────────────────────────────────────────


class Resultado(Enum):
    APROBAR = "aprobar"
    DENEGAR = "denegar"
    REVISAR = "revisar"


@dataclass(frozen=True)
class Caso:
    id: int
    edad: int
    ingresos: Decimal
    deuda: Decimal
    dependientes: int
    alertas: int

    @property
    def ratio_endeudamiento(self) -> Decimal:
        if self.ingresos <= 0:
            return Decimal("999")
        return self.deuda / self.ingresos

    @property
    def capacidad_pago(self) -> Decimal:
        return self.ingresos - self.deuda / Decimal("12") - Decimal(self.dependientes) * Decimal("150")

    @property
    def puntuacion(self) -> int:
        p = 100
        p -= int(self.ratio_endeudamiento * 100)
        p += min(int(self.ingresos / 100), 30)
        p -= self.dependientes * 5
        p -= self.alertas * 20
        p += 10 if 25 <= self.edad <= 65 else -10
        return max(0, min(100, p))


@dataclass
class Decision:
    caso_id: int
    resultado: Resultado
    regla: str
    puntuacion: int
    evaluadas: list[str] = field(default_factory=list)


# ── Reglas (orden estricto: la primera que dispara decide) ────────────────

Regla = tuple[str, Callable[[Caso], bool]]


def reglas() -> list[Regla]:
    return [
        ("menor_de_edad", lambda c: c.edad < 18),
        ("sin_ingresos", lambda c: c.ingresos <= 0),
        ("alerta_fraude", lambda c: c.alertas >= 2),
        ("endeudamiento_critico", lambda c: c.ratio_endeudamiento > Decimal("0.65")),
        ("capacidad_negativa", lambda c: c.capacidad_pago < 0),
        ("edad_jubilacion", lambda c: c.edad > 70),
        ("dependientes_excesivos", lambda c: c.dependientes > 5),
        ("endeudamiento_alto", lambda c: c.ratio_endeudamiento > Decimal("0.45")),
        ("alerta_menor", lambda c: c.alertas == 1),
        ("puntuacion_baja", lambda c: c.puntuacion < 30),
        ("puntuacion_media", lambda c: c.puntuacion < 60),
        ("ingresos_altos", lambda c: c.ingresos > Decimal("5000")),
        ("endeudamiento_bajo", lambda c: c.ratio_endeudamiento < Decimal("0.20")),
        ("puntuacion_alta", lambda c: c.puntuacion >= 85),
        ("sin_historial", lambda c: c.deuda == 0),
    ]


# Decisión por regla: qué resultado implica cada una.
RESULTADO_POR_REGLA = {
    "menor_de_edad": Resultado.DENEGAR,
    "sin_ingresos": Resultado.DENEGAR,
    "alerta_fraude": Resultado.DENEGAR,
    "endeudamiento_critico": Resultado.DENEGAR,
    "capacidad_negativa": Resultado.DENEGAR,
    "edad_jubilacion": Resultado.REVISAR,
    "dependientes_excesivos": Resultado.REVISAR,
    "endeudamiento_alto": Resultado.REVISAR,
    "alerta_menor": Resultado.REVISAR,
    "puntuacion_baja": Resultado.REVISAR,
    "puntuacion_media": Resultado.REVISAR,
    "ingresos_altos": Resultado.APROBAR,
    "endeudamiento_bajo": Resultado.APROBAR,
    "puntuacion_alta": Resultado.APROBAR,
    "sin_historial": Resultado.APROBAR,
}


# ── Motor ─────────────────────────────────────────────────────────────────


def decidir(caso: Caso, tabla: list[Regla]) -> Decision:
    evaluadas: list[str] = []
    for nombre, condicion in tabla:
        evaluadas.append(nombre)
        if condicion(caso):
            return Decision(
                caso_id=caso.id,
                resultado=RESULTADO_POR_REGLA[nombre],
                regla=nombre,
                puntuacion=caso.puntuacion,
                evaluadas=evaluadas,
            )
    return Decision(caso.id, Resultado.REVISAR, "sin_regla", caso.puntuacion, evaluadas)


def ejecutar(casos: list[Caso]) -> list[Decision]:
    tabla = reglas()
    return [decidir(c, tabla) for c in casos]


# ── Generación de casos (idéntica en ambos stacks) ────────────────────────


def generar(n: int) -> list[Caso]:
    """Generador determinista: mismos casos en Python y en M."""
    out = []
    for i in range(n):
        out.append(
            Caso(
                id=i,
                edad=18 + (i * 7) % 60,
                ingresos=Decimal(500 + (i * 137) % 6000),
                deuda=Decimal((i * 313) % 8000),
                dependientes=(i * 3) % 7,
                alertas=(i * 5) % 3,
            )
        )
    return out


# ── Salida ────────────────────────────────────────────────────────────────


def resumen(decisiones: list[Decision]) -> dict:
    por_resultado: dict[str, int] = {}
    por_regla: dict[str, int] = {}
    for d in decisiones:
        por_resultado[d.resultado.value] = por_resultado.get(d.resultado.value, 0) + 1
        por_regla[d.regla] = por_regla.get(d.regla, 0) + 1
    return {"por_resultado": por_resultado, "por_regla": por_regla}


if __name__ == "__main__":
    import sys

    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10000

    t0 = perf_counter()
    casos = generar(n)
    decisiones = ejecutar(casos)
    ms = (perf_counter() - t0) * 1000

    r = resumen(decisiones)
    salida = {
        "n": n,
        "ms": round(ms, 2),
        "por_resultado": dict(sorted(r["por_resultado"].items())),
        "por_regla": dict(sorted(r["por_regla"].items())),
        "huella": sum(d.puntuacion * (i + 1) for i, d in enumerate(decisiones)),
    }
    print(json.dumps(salida, ensure_ascii=False, indent=2))
