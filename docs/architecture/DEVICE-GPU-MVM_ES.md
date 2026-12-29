# DEVICE `gpu:*` — cómputo en GPU desde M-Light

[English](DEVICE-GPU-MVM.md)

Estado: **en `main`** desde el 2026-12-12 (PR #9 + PR #10).
Feature: **`gpu`**, opt-in. El build por defecto, el nodo musl de 1,3 MB y el
target `wasm32` **no cambian**: todo el módulo está bajo
`#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]`.

---

## 1. Por qué existe

Una fase de simulación (ECOS·SIM) es aritmética pura sobre estado *array-of-structs*:
energía, edad, genes, posición de N agentes. En M se resuelve con `FOR` sobre 10⁵–10⁶
de filas. Eso es exactamente lo que una GPU hace 20 veces más rápido… hasta que el
transporte se come la ganancia.

El principio es el mismo que en `llm:call`: **M decide la fase; la GPU ejecuta sólo la
parte numérica.** La PDB sigue siendo la fuente de verdad y M sigue siendo quien manda.
La GPU no «piensa» ni decide nada.

## 2. Operaciones

| llamada | qué hace |
|---|---|
| `$DEVICE("gpu:info")` | `1;backend=vulkan adapter="…" driver="…" max_buffer_mb=… stride=… ops=…` |
| `$DEVICE("gpu:upload",<json estado>)` | sube el estado SoA al buffer del host |
| `$DEVICE("gpu:run",<kernel>,<iters>)` | ejecuta `needs_step`, `stencil` o `gdist` |
| `$DEVICE("gpu:download",<n>)` | baja los primeros `n` agentes (32 KB a 4.096) |
| `$DEVICE("gpu:release")` | libera buffers residentes |

Código real:

```m
W $DEVICE("gpu:info")
; -> 1;backend=vulkan adapter="AMD Radeon R7 Graphics" driver="22.6.1" \
;    max_buffer_mb=2048 stride=8 ops=needs_step,stencil;resident_floats=0

W $DEVICE("gpu:upload",ESTADO),$DEVICE("gpu:run","needs_step",3)
W $DEVICE("gpu:download",16)
; -> [18.8,19.22,29.0,14.0]
```

### `gdist` — distancia del punto 0 a todos (GIS)

Estado = pares `(lat, lon)` en `f32`: `[lat0, lon0, lat1, lon1, …]`. El kernel
mide **todos los puntos contra el punto 0** y escribe el km en el hueco de la
lat de cada punto (`st[2+i*2]`). Es la misma fórmula que `GDIST.m` del MVM
(equirectangular con `cos(lat)` por polinomio — el MVM no tiene `sin`/`cos`).

```m
; un centro (Pamplona) y N puntos por Navarra, como array JSON
W $DEVICE("gpu:upload",PUNTOS),$DEVICE("gpu:run","gdist",1)
W $DEVICE("gpu:download",64)          ; km de los primeros 32 puntos
```

Tolerancia: f32(GPU) vs f64(MVM) → **maxdiff 2,0·10⁻⁴ km (20 cm)** en 300
puntos de hasta 60 km (test `gdist_coincide_con_cpu`, tope 1 m).

## 3. Contrato (lo que un llamante puede asumir)

1. **Sin adapter no hay `Err`.** Devuelve `0;reason=…`. El *fallback* a la fase en M es
   parte del contrato, no un caso de error: en un nodo sin GPU el código M sigue
   funcionando igual, sólo más lento.
2. **`Err` se reserva para uso incorrecto**: JSON inválido, operación desconocida,
   `upload` con longitud que no es múltiplo del `stride`.
3. **`f32` en la GPU, `f64` en el MVM.** No dan el mismo bit. Cualquier camino rápido
   que sustituya un cálculo del intérprete **exige test diferencial** (hoy: `maxdiff`
   1,9e-6 frente al tope 1e-3, medido en Intel UHD y en R7).
4. **Estado residente, no snapshot por tick.** Subir 30 MB cuesta milisegundos; hacerlo
   cada tick tira el beneficio. Ver §6.

## 4. Arquitectura: el estado de la GPU es del HOST, no del proceso

Esto costó tres bloqueantes en la revisión del PR #9. El diseño original tenía el
dispositivo y los *uniforms* en `static`/`OnceLock`, es decir **por proceso**:

| elemento | antes | ahora | por qué |
|---|---|---|---|
| device / queue / pipelines | `STATE: OnceLock` global | **`GpuCore`** (por proceso, cachea también el `Err` del init) | el device sí es caro de crear y sí se comparte |
| `params` (uniforms, 16 B) | global del proceso | **`GpuSlot`** (por host) | con dos hosts, `stencil` leía `n=2000` pidiendo `n=16` |
| estado del host (`data`) | global | **`GpuSlot`** | dos sesiones se pisaban |
| host clonado (`Clone`) | heredaba el global | **slot vacío** | un host clonado es un host nuevo |

La regla quedó igual que la de `^GLOBAL` y la del pool LLM: **lo del proceso se
comparte; lo de la sesión, no.** Y el `Err` del init también se cachea: `gpu:info` sin
GPU costaba **733 ms cada vez**; ahora 733 ms la primera y 0 ms después.

Ficheros: `src/gpu.rs` (`GpuCore`, `GpuSlot`), `src/host.rs` (campo `gpu: GpuSlot` en
los constructores del host + `impl Clone`).

## 5. Medido

### 5.1 Escalado, fase `needs_step`, estado SoA de 8 `f32`/agente

L13 — Intel UHD Graphics (i7-10510U), backend **vulkan**, 2026-12-12, **mediana de 5
pasadas**, 1 M de agentes:

| | valor |
|---|---|
| kernel | **7,43 ms** (rango 7,05–9,94) |
| CPU 1 hilo | **142,9 ms** (rango 127,9–173,7) |
| **GPU/CPU** | **18,4×** (rango 17,2–20,8×) |

asus `.20` — AMD Radeon R7 Graphics, backend **vulkan**, 2026-12-12, **mediana de 6
pasadas**, 1 M de agentes:

| | valor |
|---|---|
| kernel | **6,36 ms** (rango 6,26–6,70) |
| CPU 1 hilo | **181 ms** (rango 169,5–186,9) |
| **GPU/CPU** | **27,6×** (rango 27,1–29,8×) |

> El «40×» que circuló con el PR es una **pasada suelta** en la R7 con el CPU de
> referencia en su mínimo. La mediana honesta de ese mismo par es 27,6×. Las dos
> máquinas dan distinto porque **el par (GPU, CPU) es distinto**: el kernel es casi
> igual (6,4 vs 7,4 ms), lo que cambia es el intérprete de referencia.

### 5.3 Kernel `gdist` (GIS), AMD Radeon R7 del asus, Vulkan, 2026-12-19

Medido con `gpu_bench --gis` (mínimo de 3 corridas, warm-up previo):

| n puntos | kernel ms | CPU 1 hilo ms | GPU/CPU | subir ms | JSON ms |
|---|---|---|---|---|---|
| 100 | 0,26 | 0,00 | 0,0× | 0,0 | 0,0 |
| 1 000 | 0,27 | 0,02 | 0,1× | 0,0 | 0,1 |
| 10 000 | 0,30 | 0,14 | 0,5× | 0,1 | 1,0 |
| 100 000 | 0,94 | 1,22 | **1,3×** | 0,5 | 11,7 |
| 1 000 000 | 2,26 | 12,51 | **5,5×** | 1,7 | 124,3 |

**Cruce de rentabilidad: ~50 000 puntos.** Por debajo manda el dispatch
(~0,25 ms); por encima la GPU gana y a 10⁶ da 5,5×. **El JSON de frontera
sigue siendo el cuello** (124 ms a 10⁶ vs 2,26 ms de kernel, 55×): cualquier
uso serio vuelve a ser lote desde la PDB/fichero o estado residente + deltas.
Para un radio GIS normal (10²–10⁴ inmuebles) **CPU gana** y el kernel es
innecesario — el device existe para el día que haya 10⁵–10⁶ coordenadas
(una España entera, varios orígenes).

### 5.2 Costes de frontera a 1 M (L13, mediana)

| concepto | coste | comparación |
|---|---|---|
| kernel | **7,4 ms** | 1× |
| `upload` del estado | **45,7 ms** (rango 7,8–52,7) | 6× |
| `download` (4.096 agentes) | 2,0 ms | — |
| **serialización JSON** | **471,5 ms** | **63× el kernel** |

En la R7 el JSON sale por **463 ms** de mediana: el mismo diagnóstico en otra GPU.

**Conclusión operativa:** con texto dentro de una llamada M, el 90 % del tiempo es
`serde_json`. El kernel no es el cuello. Cualquier uso serio va por **lote desde la PDB o
fichero**, o por estado residente + deltas. Y por debajo de ~10⁴ agentes la GPU **pierde**:
el dispatch (~0,8 ms) pesa más que el trabajo.

## 6. Límites conocidos (no son bugs, son decisiones)

1. **El binario desplegable no lleva GPU.** Los nodos musl *static* no cargan el ICD
   (`vulkan-1.dll` / `amd-vulkan64.json`). GPU es **otro perfil de build**.
2. **`stencil` no usa doble buffer.** Es conservativo (probado: difunde el pico y no
   pierde masa), pero el resultado depende del orden de visita. Si se necesita
   determinismo bit a bit, hay que añadir doble buffer.
3. **`upload` coacciona `"x"`/`null` a `0.0`** en silencio. Es decisión de contrato,
   no descuido: pendiente de confirmar con el autor del PR.
4. **`sys:has` responde por build, no por runtime**: dice que hay GPU si el binario se
   compiló con la feature, no si el adapter existe. Para saberlo de verdad: `gpu:info`.

## 7. Cómo probarlo

```bash
# compilar (necesita el ICD; en Windows con drivers AMD/NVIDIA/Intel ya está)
cargo check --release --features gpu

# tests del device (se saltan con mensaje si no hay adapter)
cargo test --release --features gpu --lib gpu
cargo test --release --features gpu --test gpu_device

# banco de escalado 1k–1M
cargo run --release --features gpu --example gpu_bench
```

**Cinco pasadas sin `--test-threads=1`** es el examen de verdad: ahí se ve si dos hosts
comparten estado. Firmas de fallo:

| mensaje | significa |
|---|---|
| `pos 0: gpu=0 esperado=18.8` | hay estado compartido entre hosts |
| `stencil no es conservativo: min=… max=…` | `params` volvió a ser del proceso |
| `el pico no se difundio` | el kernel no ejecuta el bucle |
| `test result: ok. 0 passed` | la feature no se aplicó (`--features` mal escrito) |

En una máquina Windows ajena hay dos trampas medidas: `copy`/`scp` **conservan el mtime**
y `cargo` no recompila (forzar con PowerShell), y `cargo test` **para en el primer target
que falla** (usar `--no-fail-fast`).
