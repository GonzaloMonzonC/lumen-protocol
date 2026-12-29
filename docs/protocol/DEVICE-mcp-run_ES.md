# `$DEVICE("mcp:run")` — ejecutar una rutina en otro nodo, con prueba

[English](DEVICE-mcp-run.md)

> **Por qué existe este documento.** El device se implementó el 7-dic-2026
> (commit `13eec51`, *"device mcp:run: firma la orden con la clave del nodo"*) y el
> 8-dic se certificó entre dos nodos reales. Hasta hoy **no estaba documentado en
> ningún sitio del protocolo**: existía el código y la costumbre de leerlo.
> Aquí queda el contrato medido.

[Actualizado 29-dic-2026: las rutas son de `lumen-mvm` (no `mvm-nas`) y el doc operativo es `05-flota-mcp.md`.]

---

## 1 · Qué hace y por qué existe

`mcp:run` permite que un nodo pida a **otro** nodo que ejecute una rutina M en su
propio motor, y que el receptor tenga **pruebas** de quién se lo pidió.

No es RPC abierto. Es una **orden firmada con límites explícitos**: lista blanca de
rutinas, clave registrada en la flota, ventana temporal y anti-replay. La pregunta
que responde no es *"¿puedo ejecutar aquí?"* sino *"¿quién eres, y te tengo en mi
registro de confianza?"*.

```m
S r=$DEVICE("mcp:run", servidor, "MCPRUTINA")
```

---

## 2 · Las cinco puertas (medidas, no deducidas)

Implementación: `lumen-m-light/src/host.rs` (`mcp:run`) (el llamante firma) y
`lumen-mvm/src/serve.rs` (head: `mcp_run`) (el receptor verifica).

| # | Puerta | Qué comprueba | Error si falla |
|---|---|---|---|
| 1 | **Prefijo** | la rutina empieza por `^CONFIG("mcp_prefijo")` (defecto `MCP`), sin `^` ni espacios | `rutina no permitida: solo prefijo MCP, sin ^ ni espacios` |
| 2 | **Firma** | cabeceras `X-Lumen-Clave`, `-Firma`, `-Ts`, `-Seq` presentes y válidas | `mcp_run exige firma de nodo (X-Lumen-Clave, -Firma, -Ts, -Seq)` |
| 3 | **Confianza** | la clave está en `^FLOTA(<barco>,"clave")` **del receptor** | `la clave … no esta en ^FLOTA (confianza no)` |
| 4 | **Ventana** | `\|ahora − ts\| ≤ 300 s` | `fuera de ventana temporal` |
| 5 | **Anti-replay** | `seq > último seq` de esa clave (`^MCPSEQ`) | `seq repetido o retrocedido` |

Las cinco se probaron **en positivo y en negativo**. Las tres primeras tienen su
mensaje de rechazo verificado en vivo.

---

## 3 · El mensaje canónico

```
MCP-RUN/v1\n<clave_publica_hex_lowercase>\n<rutina>\n<ts>\n<seq>
```

Firmado con **ed25519** usando la semilla del nodo llamante. La clave pública va
dentro del mensaje (no solo en la cabecera): así la firma cubre también la
identidad declarada y no se puede cambiar una sin romper la otra.

La identidad del nodo es `clave.key` = **semilla ed25519 de 32 bytes en hex**.
La pública se deriva:

```python
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
sk = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(semilla_hex))
pk = sk.public_key().public_bytes(
    encoding=serialization.Encoding.Raw,
    format=serialization.PublicFormat.Raw).hex()
```

---

## 4 · La evidencia (8-dic-2026)

L13 pide a surface6 que ejecute `MCPINFO`:

```json
{"routine":"MCPINFO","seq":3295480,
 "output":"NODO=surface6 RAG_DOCS=241 MODO_RUTAS=35 [Completed]"}
```

El output lo generó **el motor del receptor**: su nombre de nodo, su número de
documentos RAG y la longitud de su propia clave DeepSeek. No es una simulación del
llamante — es la prueba de que la rutina corrió allí.

La rutina la escribe el receptor:

```m
MCPINFO ; rutina de certificacion mcp_run
 S nn=$G(^SYSINFO("nodo"))
 W "NODO=",nn," RAG_DOCS="
 S k="",n=0 F  S k=$O(^RAG("doc",k)) Q:k=""  S n=n+1
 W n," MODO_RUTAS=",$L($G(^CONFIG("llm_key_deepseek"))),!
 Q
```

---

## 5 · Tres comportamientos que sorprenden (y son correctos)

### 5.1 · `^FLOTA` se cachea al arrancar

El receptor lee el registro **una vez, al arrancar**. Registrar una clave no surte
efecto hasta reiniciar el servicio.

Síntoma desconcertante: la PDB tiene la clave (64 chars) y `mcp_run` sigue
diciendo *"no esta en ^FLOTA"*. Verificado dos veces.

**Orden correcto: registrar, y después reiniciar.**

Esto tiene una consecuencia de diseño que conviene decir en voz alta: la lista de
confianza es **estable por construcción**. Un par no puede colarse en caliente
porque el receptor ni siquiera vuelve a leer el registro.

### 5.2 · Nadie puede auto-registrarse en `^FLOTA`

El descubrimiento LAN encuentra nodos y escribe en `^NODOS` con
`confianza=si|no` — pero **solo consulta** `^FLOTA`, nunca escribe en ella.

Y el camino remoto está cerrado por el otro lado:

```
pdb_set FLOTA → {"error":"namespace FLOTA no escribible por MCP"}
```

`pdb_set` niega los namespaces de sistema: `CONFIG`, `SYS`, `FLOTA`, `LLMKEY`,
`NODOS`, `SECRETS`. Un par no puede cambiarte la configuración, la identidad ni el
registro de confianza.

**Si el descubrimiento auto-confirmara, cualquier máquina de la LAN podría ejecutar
rutinas remotas.** La confianza es una lista blanca explícita y ese es el punto.

### 5.3 · Una rutina creada por otro proceso se ejecuta sin reiniciar el nodo

El receptor resuelve la rutina **en caliente**: si no está en memoria, la toma de
`^RUTINAS`. Eso permite que un cron o un proceso de evolución cree una rutina y el
par la ejecute sin tocar el servicio.

---

## 6 · Lo que `mcp:run` NO es

- **No es ejecución arbitraria.** Sin prefijo permitido no entra nada; sin clave en
  `^FLOTA`, tampoco.
- **No es bidireccional por defecto.** El receptor ejecuta y devuelve la salida;
  no devuelve un canal para seguir mandando.
- **No hay revocación.** Si una clave se filtra, hoy no existe lista de revocación
  (limitación ya reconocida en ADR-004).
- **No atraviesa NAT.** Como el descubrimiento: fuera de la LAN, el nodo sigue
  siendo invisible.
- **No hay cuota por par.** El tope es `ms` (máximo 2000) por llamada, no un
  presupuesto acumulado.

---

## 7 · Lo que no se ha probado

- **Rotación de `clave.key`** de un nodo y propagación a los `^FLOTA` de los demás.
- **Concurrencia**: varias órdenes `mcp:run` simultáneas contra el mismo receptor.
- **Reinicio en mitad de una orden**: qué pasa si el receptor cae entre la
  verificación de firma y el `set` de `^MCPSEQ`.
- **Flota de más de cuatro nodos**, y con latencias de red no despreciables.

---

## 8 · Dónde está cada cosa

| Pieza | Fichero |
|---|---|
| El llamante firma | `lumen-m-light/src/host.rs` (`mcp:run`) |
| El receptor verifica | `lumen-mvm/src/serve.rs` (`mcp_run`) |
| Identidad ed25519 | `lumen-flota/src/identidad.rs` |
| Registro de flota | `lumen-nodo/src/host_mvm.rs` (`registro_de_flota`) |
| Descubrimiento | `lumen-mvm/src/net.rs` + `lumen-flota/src/servicio_anuncio.rs` |
| Doc operativa y trampas | `lumen-mvm/docs/servidor-llm/05-flota-mcp.md` |
