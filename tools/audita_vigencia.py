#!/usr/bin/env python3
"""audita_vigencia.py — busca afirmaciones de estado DESFASADAS en docs/.

Nace del banco de conflictos (17-dic-2026): un doc viejo dice «sigue pendiente» y
otro posterior dice que ya está hecho. Hasta ahora eso se encontraba a mano.
Este auditor barre TODOS los .md del repo y propone candidatos ordenados.

Para cada .md (sin history/ ni archive/):
  - fecha  : la más reciente citada en la cabecera (mismo criterio que corpus_rag.py);
             si no hay, la de creación en git (--follow);
  - estado : campo **Estado:** / Estado: / **Status:**;
  - afirmación: línea con frase de estado que envejece (pendiente, no implementado,
    sin implementar, sin código, no existe, no empezado, todavía no, aún no...).
Cruza cada afirmación con docs MÁS NUEVOS que comparten tema (>=2 palabras
distintivas) y contienen vocabulario de resolución (implementado, hecho, verificado,
cerrado, existe, funciona...). Salida: candidatos ordenados por puntuación.

NO sustituye a la verificación: cada candidato se comprueba en el código o en el doc
nuevo antes de tocar nada, y el arreglo lleva nota fechada (ver conflictos.json).

Uso:
  python3 tools/audita_vigencia.py
  python3 tools/audita_vigencia.py --top 25 --min-score 3 --out VIGENCIA-CANDIDATOS.md
"""
from __future__ import annotations

import argparse
import pathlib
import re
import subprocess
import unicodedata

RAIZ = pathlib.Path(__file__).resolve().parent.parent
DOCS = RAIZ / "docs"
EXCLUIR = ("history/", "archive/")

MESES = {"ene": 1, "feb": 2, "mar": 3, "abr": 4, "may": 5, "jun": 6,
         "jul": 7, "ago": 8, "sep": 9, "set": 9, "oct": 10, "nov": 11, "dic": 12}
RE_FECHA_ISO = re.compile(r"\b(20\d\d)-(\d\d)-(\d\d)\b")
RE_FECHA_ES = re.compile(r"\b(\d{1,2})[-/ ]([A-Za-z]{3})[-/ ](20\d\d)\b")

FRASES = re.compile(
    r"(sigue pendiente|sigue sin|queda pendiente|pendiente de|sin implementar|sin c[oó]digo|"
    r"no implementad\w*|no est[aá] implementad\w*|no existe\w*|no empezad\w*|no hay c[oó]digo|"
    r"todav[ií]a no|a[uú]n no|nada implementad\w*|sin cablear|no est[aá] cablead\w*|"
    r"falta implementar|no se ha implementado)", re.I)
RESUELTO = re.compile(
    r"(implementad\w*|hecho y medido|cerrad\w*|verificad\w*|cablead\w*|"
    r"s[ií] existe|ya existe|funciona|en producci[oó]n|resuelt\w*)", re.I)

STOP = set("""
lumen protocolo protocol nodos nodo mismo misma misma cuando donde porque entre sobre tambien
esto esta este estas estos esas esos para como pero solo sino aunque desde hasta tener
hace hacen hecho hacer sido fueron estaba estan queda quedan queda todo toda todos todas
parte partes otra otro otras otros cada cosa cosas forma manera puede pueden debo debe
estado estados documento documentos linea lineas debeian tiene tienen segun adr docs code.
""".split())


def sin_acentos(s: str) -> str:
    return unicodedata.normalize("NFKD", s).encode("ascii", "ignore").decode().lower()


def fecha_de(cab: str) -> str:
    cand = []
    for m in RE_FECHA_ISO.finditer(cab):
        cand.append((int(m.group(1)), int(m.group(2)), int(m.group(3))))
    for m in RE_FECHA_ES.finditer(cab):
        mes = MESES.get(m.group(2).lower()[:3])
        if mes:
            cand.append((int(m.group(3)), mes, int(m.group(1))))
    cand = [c for c in cand if 1 <= c[1] <= 12 and 1 <= c[2] <= 31]
    if not cand:
        return ""
    y, mo, d = max(cand)
    return f"{y:04d}-{mo:02d}-{d:02d}"


def estado_de(cab: str) -> str:
    m = re.search(r"\*\*(?:Estado|Status)\*\*\s*:\s*([^\n|]{0,100})", cab, re.I)
    if not m:
        m = re.search(r"\*\*(?:Estado|Status)\s*:\*\*\s*([^\n|]{0,100})", cab, re.I)
    if not m:
        m = re.search(r"^(?:> )?(?:Estado|Status)\s*:\s*([^\n|]{0,100})", cab, re.I | re.M)
    return re.sub(r"[*_`]", "", m.group(1)).strip()[:80] if m else ""


def git_creado(rel: str) -> str:
    try:
        out = subprocess.run(["git", "-C", str(DOCS), "log", "--follow", "--format=%cs", "--", rel],
                             capture_output=True, text=True, timeout=15)
        fechas = [x.strip() for x in out.stdout.splitlines() if x.strip()]
        return min(fechas) if fechas else ""
    except Exception:
        return ""


def palabras(t: str) -> set[str]:
    t = sin_acentos(t)
    ws = re.findall(r"[a-z][a-z0-9_\-]{3,}", t)
    return {w for w in ws if w not in STOP and len(w) >= 4}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--top", type=int, default=30)
    ap.add_argument("--min-score", type=int, default=3)
    ap.add_argument("--out", default="")
    a = ap.parse_args()

    docs = []
    for f in sorted(DOCS.rglob("*.md")):
        rel = f.relative_to(DOCS).as_posix()
        if rel.startswith(EXCLUIR):
            continue
        crudo = f.read_text(encoding="utf-8", errors="replace")
        cab = crudo[:1200]
        fe = fecha_de(cab)
        gf = "" if fe else git_creado(rel)
        fecha = fe or gf
        docs.append({
            "rel": rel, "fecha": fecha, "gf": gf or fecha, "estado": estado_de(cab),
            "txt": crudo, "pal": palabras(crudo),
            "claims": [],
        })

    n_claims = 0
    for d in docs:
        for ln in d["txt"].splitlines():
            s = ln.strip()
            if not s or len(s) < 12 or s.startswith("#"):
                continue
            if "actualizado" in sin_acentos(s) or "decia" in sin_acentos(s):
                continue  # notas de correccion nuestras: no son claims
            if FRASES.search(s):
                d["claims"].append(s[:220])
                n_claims += 1

    # lineas de un doc con vocabulario de resolucion (para exigir misma linea)
    for d in docs:
        d["res"] = []
        for ln in d["txt"].splitlines():
            if RESUELTO.search(ln):
                d["res"].append((ln.strip()[:220], palabras(ln)))

    candidatos = []
    for d in docs:
        for c in d["claims"]:
            pc = palabras(c)
            if len(pc) < 2:
                continue
            for e in docs:
                if e["rel"] == d["rel"] or not e["fecha"] or not d["fecha"]:
                    continue
                if e["fecha"] <= d["fecha"]:
                    continue  # solo docs MAS NUEVOS
                comunes = pc & e["pal"]
                if len(comunes) < 2:
                    continue
                # la resolucion tiene que estar en una LINEA del doc nuevo que comparta
                # >=2 palabras con el claim (asi no vale un 'verificado' de otro tema)
                linea_res = ""
                for ln, pl in e["res"]:
                    if len(pc & pl) >= 2:
                        linea_res = ln
                        break
                if not linea_res:
                    continue
                score = len(comunes)
                # bonus si el doc nuevo lo declara en su cabecera (Estado/Fecha)
                if e["estado"] and RESUELTO.search(e["estado"]):
                    score += 2
                candidatos.append({
                    "score": score, "viejo": d["rel"], "fviejo": d["fecha"], "claim": c,
                    "nuevo": e["rel"], "fnuevo": e["fecha"], "estado_nuevo": e["estado"],
                    "linea_res": linea_res, "comunes": sorted(comunes)[:6],
                })

    candidatos.sort(key=lambda x: (-x["score"], x["viejo"], x["nuevo"]))
    # una fila por claim: el mejor candidato (si no, el mismo claim se repite)
    vistos, salida = set(), []
    for c in candidatos:
        k = (c["viejo"], c["claim"])
        if k in vistos:
            continue
        vistos.add(k)
        salida.append(c)

    con_estado = sum(1 for d in docs if d["estado"])
    con_fecha = sum(1 for d in docs if d["fecha"])
    lineas = [
        "# Vigencia de la documentación — candidatos a revisar",
        "",
        f"Generado por `tools/audita_vigencia.py` sobre {len(docs)} .md "
        f"(sin history/ ni archive/).",
        f"- docs con fecha: **{con_fecha}/{len(docs)}** · con `Estado:` reconocible: **{con_estado}**",
        f"- afirmaciones de estado encontradas: **{n_claims}** en "
        f"**{sum(1 for d in docs if d['claims'])}** docs",
        f"- candidatos (>= {a.min_score} puntos; doc nuevo + vocabulario de resolución): "
        f"**{len([x for x in salida if x['score'] >= a.min_score])}**",
        "",
        "Ojo: es una **lista de sospechosos**, no un veredicto. Cada uno se comprueba en el",
        "código o en el doc nuevo; si se confirma, se corrige con nota fechada y se añade a",
        "`lumen-wasm/corpus/conflictos.json`.",
        "",
        "| # | score | doc viejo (fecha) | frase | doc nuevo (fecha) | línea de resolución |",
        "|---|---|---|---|---|---|",
    ]
    n = 0
    for c in salida:
        if c["score"] < a.min_score:
            continue
        n += 1
        if n > a.top:
            break
        claim = c["claim"].replace("|", " ").replace("\n", " ")
        lres = c.get("linea_res", "").replace("|", " ").replace("\n", " ")
        lineas.append(f"| {n} | {c['score']} | `{c['viejo']}` ({c['fviejo']}) | {claim[:110]} | "
                      f"`{c['nuevo']}` ({c['fnuevo']}) | {lres[:130]} |")
    texto = "\n".join(lineas) + "\n"
    if a.out:
        pathlib.Path(a.out).write_text(texto, encoding="utf-8")
        print(f"escrito: {a.out}")
    print(texto[:6000] if not a.out else "")
    print(f"\nRESUMEN: docs={len(docs)} claims={n_claims} candidatos={len([x for x in salida if x['score'] >= a.min_score])}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
