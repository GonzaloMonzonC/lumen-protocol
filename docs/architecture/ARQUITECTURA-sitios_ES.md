# Arquitectura de sitios — las tres capas

[English](ARQUITECTURA-sitios.md)

> Decidido el 22-nov-2026 por Gonzalo. Sustituye la sección 3 del brief anterior.

## Las tres capas, de abajo arriba

| Capa | Sitio | Qué hace | Tono |
|---|---|---|---|
| **Motor** | `lumen-protocol.cadences.app` | **La oficial.** Documentación, protocolo, cómo se usa | Proyecto abierto. Explica, no vende |
| **Producto** | `lumen.cadences.app` | Demo y presentación de Cadences | "Una forma de verlo". Muestra |
| **Plataforma** | `ecos.cadenceslab.com` | ECOS, la capa superior | Vende |

### Por qué `.app` y no `.com`
- **`.com` vende** — es el dominio comercial del grupo (cadenceslab.com).
- **`.app` muestra** — es donde vive lo técnico y lo demostrable.

Por eso la web oficial del protocolo va en `cadences.app`: es documentación
técnica, no escaparate comercial. Aunque cadences.app también tenga productos,
el registro de esta página es "proyecto".

### La frontera LUMEN / ECOS
**Se queda como está.** No se mueve nada. Decisión explícita de Gonzalo: no es
el momento de redefinir qué se libera. La web del protocolo documenta lo que ya
es público (el repo `lumen-protocol`, MIT); no anuncia liberaciones futuras.

## Idioma

**Ambos, todo traducido.** Inglés como referencia (es el idioma del README y del
código), español completo al lado.

Implementación: selector EN/ES en la cabecera, mismo contenido en ambos.
- Un fichero por idioma, uno al lado del otro: `X.md` (inglés) y `X_ES.md`
  (español) → el sitio sirve `X.html` y `X_es.html`.
- El contenido vive en un solo sitio y se traduce; no dos webs paralelas.
- Cada página enlaza a su pareja con el enlace `idioma` de la cabecera.
- Los docs de `docs/` que estén solo en español hay que traducirlos al inglés.
  `AGENT_USE_CASES_ES.md` ya está traducido: el README enlaza
  `AGENT_USE_CASES.md` y `AGENT_USE_CASES_ES.md` desde el 29-dic-2026.
- (Sustituido: la nota del 22-nov proponía rutas `/` y `/es/` — no se
  implementaron; el sitio usa `index.html` + `index_es.html` y el enlace
  `idioma` por página.)

## Qué NO va en lumen-protocol.cadences.app
- Chat con agentes en vivo → eso es `ecos.cadenceslab.com`.
- Tono comercial, superlativos, comparativas con otros frameworks.

## Relación entre sitios
- `lumen-protocol` es la referencia técnica. Enlaza a la demo.
- `lumen` es la demo. Enlaza a la documentación.
- `ecos` es la plataforma. No se menciona desde el protocolo salvo como
  "implementación".
