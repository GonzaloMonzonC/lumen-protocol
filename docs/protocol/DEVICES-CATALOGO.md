# Device catalogue of the engine

> **GENERATED** by `tools/catalogo_devices.py` from the code.
> Do not edit by hand: it is regenerated. The «doc» column says whether the device
> appears at least once in some `.md` in the repo.

**114 devices in the code · 0 not mentioned in the documentation.**

[Español](DEVICES-CATALOGO_ES.md)

| device | space | code | doc | what it does |
|---|---|---|---|---|
| `agent:call` | agent | host.rs | yes | llama a otro agente del ecosistema |
| `audio:info` | audio | golden.rs,host.rs | yes |  |
| `audio:play` | audio | host.rs | yes | reproduce audio |
| `audio:rec` | audio | host.rs | yes | graba audio |
| `audio:say` | audio | host.rs | yes | sintetiza voz |
| `audio:vol` | audio | host.rs | yes | volumen del dispositivo |
| `cam:frame` | cam | av.rs,host.rs | yes | captura un fotograma |
| `cam:grab` | cam | host.rs | yes | captura de cámara |
| `cam:list` | cam | golden.rs,host.rs | yes |  |
| `cam:stream` | cam | host.rs | yes | flujo de cámara |
| `ddp:agent` | ddp | host.rs | yes |  |
| `ddp:get` | ddp | compiled_ddp_test.rs,t | yes | pide entradas al hub DDP |
| `ddp:health` | ddp | host.rs | yes |  |
| `ddp:pull` | ddp | host.rs | yes |  |
| `ddp:push` | ddp | host.rs | yes |  |
| `device:action` | device | transpiler.rs | yes |  |
| `embed:stats` | embed | host.rs | yes |  |
| `ext:call` | ext | ext.rs,host.rs | yes | llama a una funcion de una libreria nativa C/C++ ($DEVICE("ext:call","lib:fun",args...)) |
| `ext:info` | ext | ext.rs,host.rs | yes | librerias nativas cargadas |
| `ext:list` | ext | ext.rs,host.rs | yes | manifiesto de una libreria nativa (funciones) |
| `familia:accion` | familia | host.rs,vm.rs | yes |  |
| `fiber:await` | fiber | fiber_await.rs,host.rs | yes |  |
| `fiber:await_all` | fiber | host.rs,vm.rs | yes |  |
| `fiber:bg` | fiber | host.rs,vm.rs | yes |  |
| `file:append` | file | file.rs,host.rs | yes |  |
| `file:borrar` | file | file.rs,host.rs | yes |  |
| `file:escribir` | file | file.rs,host.rs | yes |  |
| `file:exists` | file | file.rs,host.rs | yes |  |
| `file:gpu_download` | file | file.rs,host.rs | yes |  |
| `file:gpu_upload` | file | file.rs,host.rs | yes |  |
| `file:leer` | file | file.rs,host.rs | yes |  |
| `file:leer_json` | file | file.rs,host.rs | yes |  |
| `file:listar` | file | file.rs,host.rs | yes |  |
| `file:size` | file | file.rs,host.rs | yes |  |
| `gpu:download` | gpu | gpu.rs,gpu_device.rs,h | yes |  |
| `gpu:info` | gpu | gpu.rs,gpu_device.rs,h | yes |  |
| `gpu:release` | gpu | gpu.rs,host.rs | yes |  |
| `gpu:run` | gpu | gpu.rs,gpu_device.rs,h | yes |  |
| `gpu:upload` | gpu | gpu.rs,gpu_device.rs,h | yes |  |
| `http:delete` | http | host.rs | yes | petición HTTP DELETE |
| `http:get` | http | ffi.rs,host.rs,transpi | yes | petición HTTP GET |
| `http:head` | http | host.rs | yes | petición HTTP HEAD |
| `http:post` | http | host.rs | yes |  |
| `http:put` | http | host.rs | yes | petición HTTP PUT |
| `hw:battery` | hw | host.rs,hw.rs | yes | estado de batería |
| `hw:list` | hw | host.rs,hw.rs | yes | lista de hardware |
| `hw:net` | hw | host.rs,hw.rs | yes | interfaces de red |
| `hw:rfkill` | hw | host.rs,hw.rs | yes | estado de radios |
| `hw:temp` | hw | host.rs,hw.rs | yes |  |
| `img:info` | img | golden.rs,host.rs | yes | metadatos de una imagen |
| `img:make` | img | host.rs | yes | genera una imagen |
| `img:read` | img | host.rs | yes | lee una imagen |
| `json:count` | json | golden.rs,host.rs | yes | número de elementos de un JSON |
| `json:del` | json | host.rs | yes | borra un campo de un JSON |
| `json:get` | json | golden.rs,host.rs | yes | campo de un JSON |
| `json:set` | json | host.rs | yes | modifica un campo de un JSON (por ruta con puntos/indices) |
| `kem:x25519mlkem768` | kem | handshake.rs | yes |  |
| `lan:anunciar` | lan | host.rs | yes | anuncia el nodo en la LAN |
| `lan:descubrir` | lan | host.rs | yes | descubre nodos en la LAN |
| `lan:ip` | lan | host.rs | yes | IP local del nodo |
| `llm:call` | llm | compiler.rs,golden.rs, | yes | pide una respuesta a un modelo; CEDE el turno (yield) y el host la inyecta |
| `llm:cancel` | llm | host.rs | yes |  |
| `llm:chain` | llm | host.rs | yes |  |
| `llm:fork` | llm | host.rs,transpiler.rs | yes |  |
| `llm:lat` | llm | host.rs | yes | latencia del último modelo |
| `llm:poll` | llm | host.rs | yes | consulta si hay respuesta de un llm:call previo |
| `llm:probe` | llm | vm.rs | yes | comprueba si un proveedor responde |
| `llm:tools` | llm | host.rs,vm.rs | yes |  |
| `mcp:call` | mcp | host.rs,mcp_server.rs | yes |  |
| `mcp:list` | mcp | host.rs | yes |  |
| `mcp:ping` | mcp | host.rs | yes |  |
| `mcp:tools` | mcp | host.rs | yes | catálogo de herramientas MCP |
| `pdb:json` | pdb | host.rs,lib.rs,pdb_jso | yes | lee un global y lo devuelve como JSON escapado por Rust |
| `pdb:jsonarr` | pdb | host.rs,pdb_json.rs | yes | dump de ^NS(i,n) como array JSON |
| `pdb:jsonv` | pdb | host.rs,pdb_json.rs | yes | lee un global como valor JSON (num/bool) sin escapar |
| `py:call` | py | host.rs,pyc.rs | yes | llama a un Python CALIENTE por tarjeta (proceso reutilizado, LUMEN SHM) — $DEVICE("py:call",tarjeta,metodo,query,cuerpo,[timeout]) |
| `py:status` | py | host.rs,pyc.rs | yes | estado de las tarjetas py:call (procesos vivos) |
| `rag:bench` | rag | host.rs | yes | mide el coste de una consulta |
| `rag:docs` | rag | host.rs | yes | lista los documentos del corpus (id, trozos, fecha, estado) |
| `rag:embed` | rag | host.rs,rag_embed.rs | yes | embebe un texto con el modelo local |
| `rag:embed:stats` | rag | host.rs,rag_embed.rs | yes | estado del modelo de embeddings |
| `rag:index:build` | rag | host.rs | yes | construye el índice invertido del corpus |
| `rag:query` | rag | host.rs | yes | busca en el corpus (BM25) y devuelve trozos |
| `rag:search` | rag | host.rs | yes | búsqueda documental (alias de rag:query) |
| `rag:stats` | rag | host.rs | yes | tamaño del corpus: docs y caracteres |
| `search:text` | search | host.rs | yes | búsqueda de texto |
| `search:web` | search | host.rs | yes | búsqueda web |
| `shell:exec` | shell | host.rs,shell.rs | yes | ejecuta un binario del sistema (allowlist ^CONFIG("shell_allow")), con timeout en segundos; @stdin manda el arg por stdin |
| `smith:collect` | smith | host.rs | yes | recoge los parciales de una orquestación |
| `smith:orchestrate` | smith | host.rs,vm.rs | yes |  |
| `smith:poll` | smith | host.rs | yes | estado de una orquestación |
| `smith:status` | smith | host.rs | yes | estado de Smith |
| `smith:stream` | smith | host.rs,vm.rs | yes | orquestación multi-personalidad en streaming |
| `spawn:run` | spawn | spawn.rs | yes |  |
| `sql:exec` | sql | host.rs,sql_device.rs | yes | ejecuta SQL sobre la base del nodo |
| `sql:query` | sql | host.rs,sql_device.rs | yes | consulta SQL y devuelve filas |
| `ssh:exec` | ssh | host.rs,ssh.rs | yes |  |
| `sys:devices` | sys | host.rs | yes | lista de devices disponibles |
| `sys:functions` | sys | host.rs | yes | lista de funciones M disponibles |
| `sys:has` | sys | gpu_device.rs,host.rs, | yes | ¿existe esta capacidad en este host? |
| `sys:mvm` | sys | golden.rs,host.rs | yes | identidad y versión del motor |
| `sys:ps` | sys | golden.rs,host.rs | yes | procesos vivos |
| `sys:stat` | sys | host.rs | yes | estadísticas del proceso |
| `sys:top` | sys | host.rs | yes | consumo por proceso |
| `text:ascii` | text | host.rs | yes | normaliza a ASCII |
| `text:normalize` | text | host.rs | yes | normaliza cadenas |
| `tool:describe` | tool | golden.rs,host.rs | yes | esquema de una herramienta |
| `tool:list` | tool | golden.rs,host.rs | yes | lista de herramientas |
| `user:ask` | user | host.rs,transpiler.rs, | yes | pide una respuesta a una persona; también cede el turno |
| `vec:cos` | vec | embed.rs,host.rs | yes | similitud coseno entre vectores |
| `vec:embed` | vec | embed.rs,host.rs | yes | vector de un texto (ONNX local) |
| `vec:info` | vec | embed.rs,host.rs | yes | modelo y dimensiones |
| `vec:stats` | vec | embed.rs,host.rs | yes | estado del device de vectores |
| `web:fetch` | web | host.rs | yes | descarga una URL y devuelve el contenido |

## Not documented, by space

