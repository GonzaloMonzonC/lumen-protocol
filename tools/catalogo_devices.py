#!/usr/bin/env python3
"""Genera el catálogo de devices del motor a partir del CÓDIGO.

El catálogo no se escribe a mano: se extrae del despacho de `$DEVICE("ns:accion")`
en los .rs y se cruza con los .md. Así no puede quedarse viejo en silencio, que es
exactamente lo que pasó (102 devices en código, 55 sin mencionar en docs).

Uso:  python tools/catalogo_devices.py [--salida docs/protocol/DEVICES-CATALOGO.md]
"""
from __future__ import annotations

import argparse
import pathlib
import re

RAIZ = pathlib.Path(__file__).resolve().parent.parent
RUST = RAIZ / "implementations" / "rust"
PAT = re.compile(r'"([a-z]{2,8}:[a-z0-9_:]{2,24})"')

# Literales de ejemplo o de prueba que no son devices reales.
RUIDO = {
    "ab:cd", "nombre:accion", "ns:subs", "dev:action", "sys:noexiste",
    "name:version", "query:idx", "query:scan", "index:build", "index:stats",
    # ejemplo del test de ext:nativas (suma.dll) — no es un device del motor
    "suma:suma", "suma:longitud",
}

DESCRIPCIONES = {
    "llm:call": "pide una respuesta a un modelo; CEDE el turno (yield) y el host la inyecta",
    "llm:poll": "consulta si hay respuesta de un llm:call previo",
    "llm:lat": "latencia del último modelo",
    "llm:probe": "comprueba si un proveedor responde",
    "user:ask": "pide una respuesta a una persona; también cede el turno",
    "rag:query": "busca en el corpus (BM25) y devuelve trozos",
    "rag:docs": "lista los documentos del corpus (id, trozos, fecha, estado)",
    "json:set": "modifica un campo de un JSON (por ruta con puntos/indices)",
    "json:del": "borra un campo de un JSON",
    "pdb:json": "lee un global y lo devuelve como JSON escapado por Rust",
    "pdb:jsonv": "lee un global como valor JSON (num/bool) sin escapar",
    "pdb:jsonarr": "dump de ^NS(i,n) como array JSON",
    "shell:exec": "ejecuta un binario del sistema (allowlist ^CONFIG(\"shell_allow\")), con timeout en segundos; @stdin manda el arg por stdin",
    "py:call": "llama a un Python CALIENTE por tarjeta (proceso reutilizado, LUMEN SHM) — $DEVICE(\"py:call\",tarjeta,metodo,query,cuerpo,[timeout])",
    "py:status": "estado de las tarjetas py:call (procesos vivos)",
    "ext:call": "llama a una funcion de una libreria nativa C/C++ ($DEVICE(\"ext:call\",\"lib:fun\",args...))",
    "ext:list": "manifiesto de una libreria nativa (funciones)",
    "ext:info": "librerias nativas cargadas",
    "rag:search": "búsqueda documental (alias de rag:query)",
    "rag:index:build": "construye el índice invertido del corpus",
    "rag:index:stats": "estado del índice: state, n_index, deriva",
    "rag:stats": "tamaño del corpus: docs y caracteres",
    "rag:bench": "mide el coste de una consulta",
    "rag:embed": "embebe un texto con el modelo local",
    "rag:embed:stats": "estado del modelo de embeddings",
    "vec:embed": "vector de un texto (ONNX local)",
    "vec:cos": "similitud coseno entre vectores",
    "vec:info": "modelo y dimensiones",
    "vec:stats": "estado del device de vectores",
    "sql:exec": "ejecuta SQL sobre la base del nodo",
    "sql:query": "consulta SQL y devuelve filas",
    "http:get": "petición HTTP GET",
    "http:put": "petición HTTP PUT",
    "http:delete": "petición HTTP DELETE",
    "http:head": "petición HTTP HEAD",
    "web:fetch": "descarga una URL y devuelve el contenido",
    "search:web": "búsqueda web",
    "search:text": "búsqueda de texto",
    "sys:has": "¿existe esta capacidad en este host?",
    "sys:mvm": "identidad y versión del motor",
    "sys:devices": "lista de devices disponibles",
    "sys:functions": "lista de funciones M disponibles",
    "sys:stat": "estadísticas del proceso",
    "sys:top": "consumo por proceso",
    "sys:ps": "procesos vivos",
    "agent:call": "llama a otro agente del ecosistema",
    "ddp:get": "pide entradas al hub DDP",
    "lan:ip": "IP local del nodo",
    "lan:descubrir": "descubre nodos en la LAN",
    "lan:anunciar": "anuncia el nodo en la LAN",
    "audio:say": "sintetiza voz",
    "audio:play": "reproduce audio",
    "audio:rec": "graba audio",
    "audio:vol": "volumen del dispositivo",
    "cam:frame": "captura un fotograma",
    "cam:grab": "captura de cámara",
    "cam:stream": "flujo de cámara",
    "hw:list": "lista de hardware",
    "hw:battery": "estado de batería",
    "hw:net": "interfaces de red",
    "hw:rfkill": "estado de radios",
    "img:info": "metadatos de una imagen",
    "img:make": "genera una imagen",
    "img:read": "lee una imagen",
    "json:get": "campo de un JSON",
    "json:count": "número de elementos de un JSON",
    "text:ascii": "normaliza a ASCII",
    "text:normalize": "normaliza cadenas",
    "mcp:tools": "catálogo de herramientas MCP",
    "tool:list": "lista de herramientas",
    "tool:describe": "esquema de una herramienta",
    "smith:stream": "orquestación multi-personalidad en streaming",
    "smith:poll": "estado de una orquestación",
    "smith:status": "estado de Smith",
    "smith:collect": "recoge los parciales de una orquestación",
    "sys:noexiste": "",
}


def devices() -> dict[str, set[str]]:
    out: dict[str, set[str]] = {}
    for f in RUST.rglob("*.rs"):
        if "target" in str(f):
            continue
        t = f.read_text(encoding="utf-8", errors="replace")
        for d in PAT.findall(t):
            out.setdefault(d, set()).add(f.name)
    return {k: v for k, v in out.items() if k not in RUIDO}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--salida", default="")
    a = ap.parse_args()

    docs = "\n".join(
        p.read_text(encoding="utf-8", errors="replace").lower()
        for p in RAIZ.rglob("*.md")
        if "node_modules" not in str(p) and "target" not in str(p)
    )
    devs = devices()
    filas, sin_doc = [], []
    for d in sorted(devs):
        documentado = d.lower() in docs
        if not documentado:
            sin_doc.append(d)
        filas.append((d, d.split(":")[0], ",".join(sorted(devs[d]))[:22],
                      "sí" if documentado else "**NO**",
                      DESCRIPCIONES.get(d, "")))

    total, faltan = len(filas), len(sin_doc)
    lineas = [
        "# Catálogo de devices del motor",
        "",
        "> **GENERADO** por `tools/catalogo_devices.py` a partir del código.",
        "> No editar a mano: se regenera. La columna «doc» dice si el device",
        "> aparece al menos una vez en algún `.md` del repo.",
        "",
        f"**{total} devices en el código · {faltan} sin mencionar en la documentación.**",
        "",
        "| device | espacio | código | doc | qué hace |",
        "|---|---|---|---|---|",
    ]
    for d, ns, src, doc, desc in filas:
        lineas.append(f"| `{d}` | {ns} | {src} | {doc} | {desc} |")
    lineas += ["", "## Sin documentar, por espacio", ""]
    por_ns: dict[str, list[str]] = {}
    for d in sin_doc:
        por_ns.setdefault(d.split(":")[0], []).append(d)
    for ns in sorted(por_ns):
        lineas.append(f"- **{ns}** ({len(por_ns[ns])}): " + ", ".join(f"`{x}`" for x in por_ns[ns]))
    texto = "\n".join(lineas) + "\n"

    # 29-dic-2026: convencion X.md = EN, X_ES.md = ES. El catalogo se genera en
    # los dos idiomas (mismas filas; el EN traduce la cabecera y la columna doc).
    lineas_en = [
        "# Device catalogue of the engine",
        "",
        "> **GENERATED** by `tools/catalogo_devices.py` from the code.",
        "> Do not edit by hand: it is regenerated. The «doc» column says whether the device",
        "> appears at least once in some `.md` in the repo.",
        "",
        f"**{total} devices in the code · {faltan} not mentioned in the documentation.**",
        "",
        "| device | space | code | doc | what it does |",
        "|---|---|---|---|---|",
    ]
    for d, ns, src, doc, desc in filas:
        doc_en = "yes" if doc == "sí" else ("**NO**" if doc == "**NO**" else doc)
        lineas_en.append(f"| `{d}` | {ns} | {src} | {doc_en} | {desc} |")
    lineas_en += ["", "## Not documented, by space", ""]
    for ns in sorted(por_ns):
        lineas_en.append(f"- **{ns}** ({len(por_ns[ns])}): " + ", ".join(f"`{x}`" for x in por_ns[ns]))
    texto_en = "\n".join(lineas_en) + "\n"

    if a.salida:
        destino = RAIZ / a.salida
        destino.parent.mkdir(parents=True, exist_ok=True)
        if destino.name.endswith("_ES.md"):
            (RAIZ / "docs/protocol/DEVICES-CATALOGO.md").write_text(texto_en, encoding="utf-8")
        else:
            destino.with_name(destino.stem + "_ES.md").write_text(texto, encoding="utf-8")
            destino.write_text(texto_en, encoding="utf-8")
        print(f"catálogo -> {destino} ({total} devices, {faltan} sin doc) [ES+EN]")
    else:
        print(texto[:1200])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
