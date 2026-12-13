# Plantilla de documentación de un device

> Un device es la forma que tiene el motor de pedir algo **que no puede hacer solo**:
> red, disco, un modelo, una persona, la GPU. Esta plantilla es el contrato mínimo
> para que un device esté documentado de verdad. Se valida con `rag:index:build`,
> que es el caso difícil (tiene estado, mide, y su ausencia no da error).

## Plantilla

```markdown
### `ns:accion` — una línea de qué hace

**Firma**

    W $DEVICE("ns:accion", arg1, [arg2], [arg3])

| argumento | tipo | por defecto | qué es |
|---|---|---|---|
| `arg1` | texto | — | … |

**Devuelve** — formato exacto, con un ejemplo literal de la salida.

**¿Cede el turno?** sí/no. Si sí: qué llega en `m_llm_pending()` y qué hay que
inyectar (`"1^"+texto`), y qué pasa si el host no responde.

**Errores** — qué devuelve cuando falla, y si falla en silencio (lo peor).

**Coste medido** — cifra, máquina y fecha. Sin esto, el device es una promesa.

**Dónde se usa** — ficheros del ecosistema que lo llaman. Si no lo usa nadie,
decirlo: es candidato a retirar.
```

## Por qué cada apartado

| Apartado | Qué evita |
|---|---|
| firma + tabla de argumentos | adivinar el orden de los parámetros (el motor no tiene named args) |
| salida literal | parsear «lo que parece» en vez de lo que es |
| ¿cede el turno? | el bucle de yields mal escrito: se pierde el resultado y nadie sabe por qué |
| errores | confundir «no hay índice» con «índice vacío» (nos costó horas) |
| coste medido | que alguien lo use en un bucle creyendo que es gratis |
| dónde se usa | documentar devices muertos y no enterarse |

## El caso que valida la plantilla: `rag:index:build`

### `rag:index:build` — construye el índice invertido del corpus

**Firma**

    W $DEVICE("rag:index:build", [ns], [buckets], [tmpdir])

| argumento | tipo | por defecto | qué es |
|---|---|---|---|
| `ns` | texto | `"RAG"` | espacio donde está el corpus |
| `buckets` | número | `64` | cubetas del índice |
| `tmpdir` | texto | — | directorio temporal (solo nativo) |

**Devuelve** — un resumen separado por `;`:

```
ok;docs=31971;terminos=32305;…;ms=11757
```

**¿Cede el turno?** No. Es síncrono y bloquea: en un navegador congela la pestaña
mientras dura.

**Errores** — si el corpus está vacío devuelve `ok;docs=0;…`: **no es un error**,
es un índice vacío. Y si no se construye nunca, `rag:query` **sigue funcionando**:
recorre los trozos uno a uno. Ese es el fallo silencioso que costó horas.

**Coste medido** — 31.971 trozos en **11,8 s** y 32.305 términos (nodo Asus,
13-dic-2026). Consultar con índice: **5,5 ms**. Sin índice (scan): **1.548 ms**.
La misma respuesta por los dos caminos, hash idéntico.

**Dónde se usa** — `routines/%DOCTOR.m` lo vigila vía `rag:index:stats`; el nodo
lo lanza a mano al cargar un corpus nuevo. **Ningún otro sitio lo llama
automáticamente**, y por eso el índice del Asus estuvo meses sin existir.

### `rag:index:stats` — ¿está o no está?

    W $DEVICE("rag:index:stats")

```
state=ready;ns=RAG;n_index=31971;n_reales=31971;deriva=0;totaltok=…;built_unix=…
```

- `state=ready` y `deriva=0` es lo que hay que ver.
- `state=ausente` → el nodo va por scan (283× más lento).
- ⚠️ **`$DEVICE("rag:stats")` no sirve para esto**: solo devuelve `docs=N;chars=M`.
  Confundirlos hace que un diagnóstico dé rojo por leer la fuente equivocada.

### `rag:query` — buscar

    W $DEVICE("rag:query","pregunta",[ns],[k],[filtro],[min_score])

Devuelve líneas `— [id] …`. `min_score` es la **fracción de la masa idf de la
consulta** que debe cubrir el trozo (no un porcentaje del presupuesto de memoria,
como decía la documentación del nodo hasta el 13-dic-2026).
