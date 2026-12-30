# Historial de retiradas de `docs/`

[English](HISTORIAL.md)

> Registro de documentos que **estuvieron** en `docs/` y ya no están, con el motivo.
> El contenido íntegro se conserva fuera del repo OSS (archivo privado) y en el
> historial de git.
>
> Regla: si en algún momento alguien busca «dónde estaba el documento X», la
> respuesta tiene que estar aquí, no en un commit perdido.

> No se publica en el sitio: excluido del sitio público a propósito (19-dic-2026). Vive en el repo y en GitHub.

---

## 2026-12-04 — Lote 1 del estudio de docs

Estudio de referencia: `cadenceslab-social/analisis/estudio-docs-lumen-protocol-2026-12-04/`.

| Documento retirado | Motivo | Dónde está ahora |
|---|---|---|
| `SSOT_ARQUITECTURA.md` | Arquitectura **interna del negocio**: jerarquía canónica de datos (D1/PDB/edge), esquema HMAC M2M, nombres de workers internos (Zalo, Angi, Lisa, Tom, Gon, Campo). Publicado en un repo MIT público y enlazado desde el README. | Archivo privado (`analisis/…/retirados-de-oss/`) + historial git |
| `NAS-NODO-PRUEBAS.md` | Contenía IP LAN real y el usuario SSH del NAS de pruebas. | Archivo privado + historial git |
| `PENDIENTES.md` | Backlog interno del ecosistema (agentes, HMAC, pendientes de producto). Nada que ver con el protocolo. | Archivo privado + historial git |

**Documentos saneados en el mismo lote** (no retirados, solo limpiados):

- `GUIA_VM_API_ES.md` — se quedan los endpoints públicos y el contrato `/vm/execute`; se quitaron las
  referencias a agentes internos (`Angi→KANBAN`), la URL interna del worker edge y el enlace al
  SSOT. El esquema HMAC **sigue documentado**: es parte del protocolo, no del negocio.
- `DDP-INDICE_ES.md` y `DDP-DURABILIDAD-CONFIGURABLE.md` — dejaron de enlazar `NAS-NODO-PRUEBAS.md`.
- `README.md` / `README_ES.md` — retirada la fila que apuntaba al SSOT en la tabla de documentación.

**Nota sobre el historial:** estos ficheros siguen accesibles en commits anteriores. Si afecta al
repo público, evaluar `git filter-repo` sobre las rutas retiradas (ya se hizo una purga de historial
en su día). Decidir antes de publicar la retirada.
