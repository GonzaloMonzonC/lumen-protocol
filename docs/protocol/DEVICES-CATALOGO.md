# Catálogo de devices del motor

> **GENERADO** por `tools/catalogo_devices.py` a partir del código.
> No editar a mano: se regenera. La columna «doc» dice si el device
> aparece al menos una vez en algún `.md` del repo.

**92 devices en el código · 45 sin mencionar en la documentación.**

| device | espacio | código | doc | qué hace |
|---|---|---|---|---|
| `agent:call` | agent | host.rs | **NO** | llama a otro agente del ecosistema |
| `audio:info` | audio | golden.rs,host.rs | sí |  |
| `audio:play` | audio | host.rs | **NO** | reproduce audio |
| `audio:rec` | audio | host.rs | **NO** | graba audio |
| `audio:say` | audio | host.rs | **NO** | sintetiza voz |
| `audio:vol` | audio | host.rs | **NO** | volumen del dispositivo |
| `cam:frame` | cam | av.rs,host.rs | **NO** | captura un fotograma |
| `cam:grab` | cam | host.rs | **NO** | captura de cámara |
| `cam:list` | cam | golden.rs,host.rs | sí |  |
| `cam:stream` | cam | host.rs | **NO** | flujo de cámara |
| `ddp:agent` | ddp | host.rs | sí |  |
| `ddp:get` | ddp | compiled_ddp_test.rs,t | **NO** | pide entradas al hub DDP |
| `ddp:health` | ddp | host.rs | sí |  |
| `ddp:pull` | ddp | host.rs | sí |  |
| `ddp:push` | ddp | host.rs | sí |  |
| `device:action` | device | transpiler.rs | sí |  |
| `embed:stats` | embed | host.rs | sí |  |
| `familia:accion` | familia | host.rs,vm.rs | sí |  |
| `fiber:await` | fiber | fiber_await.rs,host.rs | sí |  |
| `fiber:await_all` | fiber | host.rs,vm.rs | sí |  |
| `fiber:bg` | fiber | host.rs,vm.rs | sí |  |
| `gpu:download` | gpu | gpu.rs,gpu_device.rs,h | sí |  |
| `gpu:info` | gpu | gpu.rs,gpu_device.rs,h | sí |  |
| `gpu:release` | gpu | gpu.rs,host.rs | sí |  |
| `gpu:run` | gpu | gpu.rs,gpu_device.rs,h | sí |  |
| `gpu:upload` | gpu | gpu.rs,gpu_device.rs,h | sí |  |
| `http:delete` | http | host.rs | **NO** | petición HTTP DELETE |
| `http:get` | http | ffi.rs,host.rs,transpi | sí | petición HTTP GET |
| `http:head` | http | host.rs | **NO** | petición HTTP HEAD |
| `http:post` | http | host.rs | sí |  |
| `http:put` | http | host.rs | **NO** | petición HTTP PUT |
| `hw:battery` | hw | host.rs,hw.rs | **NO** | estado de batería |
| `hw:list` | hw | host.rs,hw.rs | **NO** | lista de hardware |
| `hw:net` | hw | host.rs,hw.rs | **NO** | interfaces de red |
| `hw:rfkill` | hw | host.rs,hw.rs | **NO** | estado de radios |
| `hw:temp` | hw | host.rs,hw.rs | sí |  |
| `img:info` | img | golden.rs,host.rs | **NO** | metadatos de una imagen |
| `img:make` | img | host.rs | **NO** | genera una imagen |
| `img:read` | img | host.rs | **NO** | lee una imagen |
| `json:count` | json | golden.rs,host.rs | **NO** | número de elementos de un JSON |
| `json:get` | json | golden.rs,host.rs | **NO** | campo de un JSON |
| `kem:x25519mlkem768` | kem | handshake.rs | **NO** |  |
| `lan:anunciar` | lan | host.rs | **NO** | anuncia el nodo en la LAN |
| `lan:descubrir` | lan | host.rs | **NO** | descubre nodos en la LAN |
| `lan:ip` | lan | host.rs | **NO** | IP local del nodo |
| `llm:call` | llm | compiler.rs,golden.rs, | sí | pide una respuesta a un modelo; CEDE el turno (yield) y el host la inyecta |
| `llm:cancel` | llm | host.rs | sí |  |
| `llm:chain` | llm | host.rs | sí |  |
| `llm:fork` | llm | host.rs,transpiler.rs | sí |  |
| `llm:lat` | llm | host.rs | **NO** | latencia del último modelo |
| `llm:poll` | llm | host.rs | **NO** | consulta si hay respuesta de un llm:call previo |
| `llm:probe` | llm | vm.rs | **NO** | comprueba si un proveedor responde |
| `llm:tools` | llm | host.rs,vm.rs | sí |  |
| `mcp:call` | mcp | host.rs,mcp_server.rs | sí |  |
| `mcp:list` | mcp | host.rs | sí |  |
| `mcp:ping` | mcp | host.rs | sí |  |
| `mcp:tools` | mcp | host.rs | sí | catálogo de herramientas MCP |
| `rag:bench` | rag | host.rs | **NO** | mide el coste de una consulta |
| `rag:embed` | rag | host.rs,rag_embed.rs | sí | embebe un texto con el modelo local |
| `rag:embed:stats` | rag | host.rs,rag_embed.rs | sí | estado del modelo de embeddings |
| `rag:index:build` | rag | host.rs | **NO** | construye el índice invertido del corpus |
| `rag:query` | rag | host.rs | sí | busca en el corpus (BM25) y devuelve trozos |
| `rag:search` | rag | host.rs | **NO** | búsqueda documental (alias de rag:query) |
| `rag:stats` | rag | host.rs | sí | tamaño del corpus: docs y caracteres |
| `search:text` | search | host.rs | sí | búsqueda de texto |
| `search:web` | search | host.rs | sí | búsqueda web |
| `smith:collect` | smith | host.rs | **NO** | recoge los parciales de una orquestación |
| `smith:orchestrate` | smith | host.rs,vm.rs | sí |  |
| `smith:poll` | smith | host.rs | **NO** | estado de una orquestación |
| `smith:status` | smith | host.rs | **NO** | estado de Smith |
| `smith:stream` | smith | host.rs,vm.rs | sí | orquestación multi-personalidad en streaming |
| `spawn:run` | spawn | spawn.rs | sí |  |
| `sql:exec` | sql | host.rs,sql_device.rs | **NO** | ejecuta SQL sobre la base del nodo |
| `sql:query` | sql | host.rs,sql_device.rs | **NO** | consulta SQL y devuelve filas |
| `ssh:exec` | ssh | host.rs,ssh.rs | sí |  |
| `sys:devices` | sys | host.rs | **NO** | lista de devices disponibles |
| `sys:functions` | sys | host.rs | **NO** | lista de funciones M disponibles |
| `sys:has` | sys | gpu_device.rs,host.rs, | sí | ¿existe esta capacidad en este host? |
| `sys:mvm` | sys | golden.rs,host.rs | sí | identidad y versión del motor |
| `sys:ps` | sys | golden.rs,host.rs | sí | procesos vivos |
| `sys:stat` | sys | host.rs | **NO** | estadísticas del proceso |
| `sys:top` | sys | host.rs | sí | consumo por proceso |
| `text:ascii` | text | host.rs | **NO** | normaliza a ASCII |
| `text:normalize` | text | host.rs | **NO** | normaliza cadenas |
| `tool:describe` | tool | golden.rs,host.rs | sí | esquema de una herramienta |
| `tool:list` | tool | golden.rs,host.rs | sí | lista de herramientas |
| `user:ask` | user | host.rs,transpiler.rs, | sí | pide una respuesta a una persona; también cede el turno |
| `vec:cos` | vec | embed.rs,host.rs | **NO** | similitud coseno entre vectores |
| `vec:embed` | vec | embed.rs,host.rs | **NO** | vector de un texto (ONNX local) |
| `vec:info` | vec | embed.rs,host.rs | **NO** | modelo y dimensiones |
| `vec:stats` | vec | embed.rs,host.rs | **NO** | estado del device de vectores |
| `web:fetch` | web | host.rs | sí | descarga una URL y devuelve el contenido |

## Sin documentar, por espacio

- **agent** (1): `agent:call`
- **audio** (4): `audio:play`, `audio:rec`, `audio:say`, `audio:vol`
- **cam** (3): `cam:frame`, `cam:grab`, `cam:stream`
- **ddp** (1): `ddp:get`
- **http** (3): `http:delete`, `http:head`, `http:put`
- **hw** (4): `hw:battery`, `hw:list`, `hw:net`, `hw:rfkill`
- **img** (3): `img:info`, `img:make`, `img:read`
- **json** (2): `json:count`, `json:get`
- **kem** (1): `kem:x25519mlkem768`
- **lan** (3): `lan:anunciar`, `lan:descubrir`, `lan:ip`
- **llm** (3): `llm:lat`, `llm:poll`, `llm:probe`
- **rag** (3): `rag:bench`, `rag:index:build`, `rag:search`
- **smith** (3): `smith:collect`, `smith:poll`, `smith:status`
- **sql** (2): `sql:exec`, `sql:query`
- **sys** (3): `sys:devices`, `sys:functions`, `sys:stat`
- **text** (2): `text:ascii`, `text:normalize`
- **vec** (4): `vec:cos`, `vec:embed`, `vec:info`, `vec:stats`
