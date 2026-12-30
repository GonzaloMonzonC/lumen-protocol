# ADR-008 — Rutas dinámicas: un endpoint es una fila

[English](ADR-008-rutas-dinamicas.md)

**Estado:** aceptado e implementado · 10-dic-2026

## Un precedente de 2001

No es una idea nueva aquí: en 2001 Gonzalo construyó, en solitario, un servidor HTTP sobre
Micronetics MSM al estilo PHP/ASP — ficheros HTML con etiquetas que ejecutaban código M, con
*jobbing* de MSM para atender varias conexiones en paralelo. Veinticinco años después el
problema es el mismo: **que el HTML y la lógica vivan donde vive el dato**. Lo que cambia es
el límite: entonces era la máquina; ahora es el presupuesto de ejecución del intérprete.

## El problema

Cada endpoint nuevo del nodo exigía recompilar y redesplegar: dos minutos en
x86, dos más en ARMv7, tres máquinas. Para una pantalla de configuración o un
programa pequeño de gestión —lo que se pide a menudo— el ciclo es desproporcionado.

## Decisión

**El servidor consulta la PDB cuando una ruta no existe en el código.**

```
^RUTA("/r/hola","rutina") = "%HOLA"
^RUTA("/r/hola","auth")   = "abierto" | "firma"
^RUTA("/r/hola","ms")     = 2000
^RUTA("/r/hola","autor")  = "maat"
^RUTA("_lista")           = "/r/hola,…"
```

El contrato con la rutina son dos globales, no una firma de función:

```
ENTRADA   ^HTTP("req","metodo"/"ruta"/"query"/"cuerpo")
SALIDA    ^HTTP("res","estado"/"tipo"/"cuerpo")
```

> **ENMIENDA (28-dic-2026): la global lleva el id de la petición.**
> `^HTTP("req", …)` era **un solo juego de globales para todo el nodo** y el serve
> atiende cada conexión en su hilo: dos peticiones a la vez **se pisaban** el cuerpo
> y la respuesta (medido: `boot`+`gestiones`+`cambios`+`altas` en paralelo →
> `cambios`/`altas` devolvían 200 con 0 bytes). Ahora:
>
> ```
>                  $1 = id de petición (monótono, por proceso)
> ENTRADA    ^HTTP(<id>,"req","metodo") (…,"ruta") (…,"query") (…,"cuerpo")
> SALIDA     ^HTTP(<id>,"res","estado") ("tipo")   ("cuerpo")
> ```
>
> El id entra en la rutina como `$1` (`D ^RUTINA(id)`) y en `$J` (job_id). Además
> cada petición corre en un **host gemelo** (su propio `^HTTP`, sin mutex), así que
> pueden ir en paralelo de verdad.

Así una ruta la puede escribir cualquiera que sepa M, sin conocer el servidor.

## La duda de seguridad, y lo que la resolvió

Ejecutar una rutina desde HTTP es **ejecución remota**. El riesgo real no es el
acceso —eso lo controla `auth` y la firma— sino que **la rutina corra en el hilo
del servidor**: un bucle infinito cuelga el nodo y **un hilo de Rust no se puede
matar**.

El diseño inicial decía: ejecutar en un proceso hijo con `--ro` y timeout. Al
leer el código, la respuesta ya estaba dentro: **el intérprete cede**
(`run_slice` con presupuesto de pasos) y `mcp_run` ya lo explota con un tope de
tiempo. Una rutina que se cuelga **agota su presupuesto y se corta**, sin tocar
el hilo.

Consecuencia: **no hace falta el hijo**. La ruta corre en proceso, puede escribir
en la PDB (que es lo que necesita un formulario), y el nodo no se cae.

| | |
|---|---|
| Presupuesto por defecto | 2000 ms, máximo 5000 (`^RUTA(...,"ms")`) |
| Al agotarse | 500 con el motivo, el nodo sigue vivo |
| Escritura | permitida: la rutina es del dueño del nodo |

## Quién puede registrar una ruta

**Solo con firma de nodo** (`ruta_registrar`). Una ruta es superficie de ataque:
quien registra elige qué código se ejecuta en cada petición. El registro guarda
el autor.

`auth = "abierto"` (por defecto) o `"firma"`. Una ruta `"firma"` exige además la
firma de flota en la cabecera, como `mcp:call`.

## Rutas inexistentes

Con autenticación configurada, una ruta desconocida responde **401, no 404**: el
nodo no confirma qué rutas existen a quien no se ha identificado. Se midió y es
deliberado.

## Consecuencias

**A favor:** añadir un endpoint deja de ser un despliegue. Un agente puede
registrar una ruta y servir su propia pantalla en el mismo minuto. Y encaja con
la idea de LUMEN: *un agente es una fila*; ahora **un endpoint también**.

**En contra:** la superficie de ataque crece con cada ruta, y el nodo pasa a
alojar código escrito a mano que no pasa por revisión salvo la del que firma.
Mitigación: `^RUTA("_lista")` permite auditar en un vistazo qué hay registrado,
y cada ruta guarda su autor.

## Estado

Implementado y medido: `/r/hola` sirve HTML desde `%HOLA` sin token, con la
query intacta (`?x=1&y=2`), y responde 500 con motivo si se pasa del tope.
