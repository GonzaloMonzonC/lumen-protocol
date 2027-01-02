# Gas: un proceso aquí no es un proceso eterno

> **La diferencia con un MUMPS clásico, dicha sin rodeos.**
> En un MSM/MUMPS tradicional un job se queda en memoria toda la vida: arranca a
> las tres de la mañana y a las cinco sigue recorriendo el mismo global, ochenta
> horas si hace falta. Aquí no. Aquí un proceso **tiene presupuesto de gas** y
> **cede el turno** cuando se le acaba.

## Por qué se acota

Porque un nodo no es una máquina de un solo inquilino. En el mismo proceso conviven
el servidor HTTP, el gateway de LLM, el cron y los trabajos de los agentes: si un
bucle de M puede quedarse con el hilo para siempre, se lo queda también el nodo entero.

Un MUMPS clásico evita eso a base de no tener concurrencia. Aquí el precio se paga
al revés: **lo acotado es la unidad de ejecución** (el *slice* de gas), no el proceso.

| | MUMPS clásico | LUMEN |
|---|---|---|
| Un bucle infinito | se queda con el job (y con la máquina) | **corta: gas agotado**, devuelve el turno |
| Estado a medias | se pierde el job | **se persiste** y se reanuda en la siguiente rebanada |
| Quién controla | el operador mira `^JOB` | el nodo, por diseño |

## Cómo funciona (lo que hay de verdad en el código)

- `--gas <n>` — presupuesto por rebanada (por defecto **500.000**).
- `MAX_SLICES` — hasta **10.000** rebanadas por comando; el bucle de `run_command`
  se releva solo mientras el gas se reponga.
- Si el gas se agota **de verdad** (se acabadas las rebanadas), el comando **no ha
  terminado**: lo que ves es un estado a medias. Desde el 2-ene-2027 se dice:

  ```
  ! gas agotado: el comando NO ha terminado (N rebanadas). Es un estado a medias;
  sube --gas o parte la rutina en trozos.
  ```

  Antes no se decía nada y el síntoma era un proceso trabajando sin avanzar. Así
  pasó con la carga del corpus del protocolo: 200.270 sentencias en una sola rutina,
  el proceso iba a 21.168 de 66.752 trozos y no se quejaba.

## Lo que esto implica para quien escribe rutinas

**1. Un proceso no puede ser eterno: hay que hacerlo inagotable.**

Si la tarea es larga (recorrer un corpus, barrer un global, indexar), **no** se
escribe como un bucle que termina cuando termina el global. Se parte:

```
; en vez de un F que recorre 200.000 nodos de una vez
S desde=$G(^ESTADO("corpus","ultimo"))
D LOTE^MI_RUTINA(desde, 4000)   ; un lote por llamada
```

Y quien llama (el cron del nodo, un job, o el propio worker) repite hasta que no
haya más. Cada llamada cabe en su gas y deja el estado (^ESTADO) para la siguiente.

**2. El estado tiene que estar fuera de la rutina.**

Un proceso que se reanuda no recuerda variables locales: recuerda lo que escribió en
la PDB. Es la diferencia entre:
- *insistir*: volver a empezar y repetir trabajo (y duplicar si escribe sin CONTROL),
- *reanudar*: leer `^ESTADO(...)`, seguir donde lo dejaste, escribir el nuevo cursor.

Eso es la idempotencia: el lote se puede repetir sin efecto si se cortó a medias.

**3. Y sobre todo: el proceso debe observarse a sí mismo.**

En un MUMPS clásico alguien mira `^JOB` desde fuera. Aquí la contabilidad vive
**dentro** del nodo y se lee en el mismo lenguaje:

| Qué quiere saber | Dónde está |
|---|---|
| cuentas del servidor | `^ROUTER` |
| servicio y estado | `/health` |
| cuánto lleva, cuánto falta | la rutina **lo escribe ella misma** en `^ESTADO` |

Un proceso largo **escribe su propio avance** (`^ESTADO("corpus","hechos")=21168`)
en cada lote. Así:
- si se corta, la siguiente vuelta sabe exactamente dónde sigue;
- si se atasca, se ve (el contador no avanza) sin tener que mirar el proceso;
- quien lo lanza puede preguntar por el resultado, no adivinarlo.

**La autoreobservación no es un adorno**: es el único mecanismo coherente con un
motor acotado. Si el gas te puede cortar en cualquier punto, el proceso tiene que
**saber dónde está**, o el corte se convierte en trabajo perdido o en datos duplicados.

## Aviso para quien venga de MUMPS clásico

No es un recorte de capacidades: es un modelo de ejecución distinto.

| Idea que se trae | Cómo es aquí |
|---|---|
| «arranco el job y espero» | se parte en lotes y se reanuda, con estado en la PDB |
| «mira el job con `$JOB`» | el proceso escribe su avance en `^ESTADO` y se consulta |
| «un job puede durar días» | un comando dura un presupuesto de gas; el *trabajo* dura lo que haga falta |
| «si se cae, reinicio» | si se corta, **se reanuda** (el estado ya está escrito) |

## En una línea

**El gas no limita lo que un nodo puede hacer; limita cuánto puede hacer de una
sentada.** El trabajo largo se reparte en lotes y cada lote deja constancia de dónde
quedó — porque un proceso que puede ser cortado en cualquier punto **tiene que
observarse a sí mismo**.
