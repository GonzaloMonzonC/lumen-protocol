# Partición y reconvergencia: estado real

[English](PARTICION-DIAGNOSTICO.md)

> 2026-11-27. **El escenario del paper está cerrado y verificado contra el disco.**
> Este documento corrige el anterior, que tenía tres cosas mal.

---

## 1 · El escenario, probado de punta a punta

```
1. Dos hubs, cada uno con su mitad de la flota    ✅
2. Cada mitad escribe en su hub (partición)       ✅
3. Se restablece el enlace: convergen             ✅
```

**Medido en disco** (`sim-flota estado <dir>`), tras la reconvergencia:

```
H1: SERIES 2 · BARCO-A:gps 20 · BARCO-B:gps 20 · TOTAL 40
H2: SERIES 2 · BARCO-A:gps 20 · BARCO-B:gps 20 · TOTAL 40
```

Los dos hubs partidos acaban en el mismo estado. **Cero hechos perdidos.**

---

## 2 · Las tres correcciones al diagnóstico anterior

### 2.1 · «El modo `reunir` se perdió en un git stash» — **falso**

Estaba entero en `stash@{0}`, con su función, su dispatch y las funciones de
`hechos_wire`. Recuperado con `git stash apply` (previo `checkout` del fichero:
el working copy tenía cambios y el apply abortaba sin decirlo).

### 2.2 · «LMDB no admite dos aperturas; hacen falta dos canales mpsc» — **la solución era otra**

El fallo era real, pero el diagnóstico se quedó corto. Medido con
`tests/lmdb_multihilo.rs`:

| Vía | Resultado |
|---|---|
| Reabrir con `from_lmdb` desde el hilo | ❌ `environment already open in this program` |
| Reabrir con las MISMAS opciones | ❌ **falla igual** |
| **Clonar el host** | ✅ **funciona** |

`heed` registra los entornos abiertos por proceso y `EnvOpenOptions::open()` no
reutiliza el existente. Pero **`LmdbStore: Clone` comparte el `Env`** (es un
`Arc` interno), así que un clon lee sin reabrir — y ve lo que el principal
escriba **después** del clon (medido: 12 de 12).

**Los dos canales mpsc eran innecesarios.** Un `.clone()` hace el trabajo, sin
sincronía manual y sin riesgo de bloqueo.

### 2.3 · «El hilo no puede abrir el LMDB que el principal tiene abierto» — **cierto, pero no era el bloqueante**

El `reunir` abre su **propio** LMDB en su **propio proceso**. Eso nunca falló.
El problema intra-proceso solo afectaba al hub en caliente, y se resuelve con el
clon.

---

## 3 · Los bugs reales que aparecieron (y que nadie había visto)

Todos son la misma familia: **un índice o una estructura desalineada que
devuelve un valor plausible (0) en vez de fallar.**

| # | Bug | Cómo se vio | Arreglo |
|---|---|---|---|
| 1 | El hub hacía `join()` antes de leer el canal | el catálogo veía 1 serie de 2 y 9 hechos de 20 | persistir según llegan |
| 2 | `contabilidad[i]` con el índice del bucle exterior, no del canal | `certificado de 'BARCO-B' pero los hechos son de 'BARCO-A'` | `enumerate()` y usar `j` |
| 3 | `pendientes.remove(i)` desplazaba el vector | contabilidad desalineada | `Option::take()`, índices estables |
| 4 | El bucle de espera avanzaba en orden estricto | si la conexión 0 tardaba, la 1 no se miraba nunca | recorrer TODAS en cada vuelta |

Y uno que **no era un bug**: `aceptados=0` cuando el `reunir` apunta al mismo
directorio que el hub. Son duplicados, y la idempotencia funciona (probado en
`reconverger_dos_veces_no_duplica_hechos`).

---

## 4 · Cómo se descubre qué pedir (el catálogo)

Antes había que decirle a mano cada serie por `LUMEN_SERIES`. En cuanto la flota
cambia, la lista se queda vieja y la reconvergencia trae **cero hechos en
silencio**.

Ahora el nodo pregunta:

```
CATALOGO                    -> petición
CATALOGOR|<nodo>|<serie>    -> una entrada por mensaje
FIN                         -> fin de la lista
```

Y luego pide cada serie con `SERIE|<nodo>|<serie>`.

`LUMEN_SERIES` sigue existiendo como atajo manual para depurar, pero ya no hace
falta.

---

## 5 · Estado del código

| Pieza | Dónde | Probado |
|---|---|---|
| `hechos_store::catalogo()` | recorre HECHOS→nodo→serie | `reconvergencia.rs` |
| Mensajes `CATALOGO`/`CATALOGOR` | `hechos_wire.rs` | `reconvergencia.rs` |
| Servicio en el hub (por clon) | `sim_flota.rs` | escenario E2E |
| `reunir` con descubrimiento | `sim_flota.rs` | escenario E2E |
| Persistir según llegan | `sim_flota.rs` | escenario E2E |
| `estado <dir>` (verificación) | `sim_flota.rs` | manual |
| Lectura multihilo por clon | `lmdb_multihilo.rs` | 3 tests |

**304 tests verdes, 0 fallos.**

---

## 6 · Lo que NO está hecho

- **Fusión automática de dos ramas.** Hoy se detecta, se registra el conflicto
  firmado y se guardan las dos ramas. No se elige ganador. Eso es deliberado
  (Smith: *"no resuelvas implícitamente por max"*), pero significa que un
  conflicto real necesita un operador.
- **Escrow de propiedad.** Meses.
- **Revocación y caducidad de certificados.**
- **Réplica parcial a escala.**
- **El paper dice «sin conflictos» y «orden total».** El sistema registra
  conflictos explícitos y usa `epoch + instancia`, no un reloj de pared. Hay que
  corregir el paper para que diga lo que el sistema hace.

---

## 7 · La lección

**Cuando un fallo deja de enseñarte algo, para.**

Y la segunda: **verifica contra el artefacto, no contra el informe.** Tres veces
en esta sesión el informe (mío o del documento) decía una cosa y el disco decía
otra. `sim-flota estado <dir>` existe para eso.
