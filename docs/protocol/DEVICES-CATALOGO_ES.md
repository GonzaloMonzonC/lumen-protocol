# Catálogo de devices del motor

> **GENERADO** por `tools/catalogo_devices.py` a partir del código.
> No editar a mano: se regenera. La columna «doc» dice si el device
> aparece al menos una vez en algún `.md` del repo.

**114 devices en el código · 0 sin mencionar en la documentación.**

[English](DEVICES-CATALOGO.md)

| device | espacio | código | doc | qué hace |
|---|---|---|---|---|
| `agent:call` | agent | host.rs | sí | llama a otro agente del ecosistema |
| `audio:info` | audio | golden.rs,host.rs | sí |  |
| `audio:play` | audio | host.rs | sí | reproduce audio |
| `audio:rec` | audio | host.rs | sí | graba audio |
| `audio:say` | audio | host.rs | sí | sintetiza voz |
| `audio:vol` | audio | host.rs | sí | volumen del dispositivo |
| `cam:frame` | cam | av.rs,host.rs | sí | captura un fotograma |
| `cam:grab` | cam | host.rs | sí | captura de cámara |
| `cam:list` | cam | golden.rs,host.rs | sí |  |
| `cam:stream` | cam | host.rs | sí | flujo de cámara |
| `ddp:agent` | ddp | host.rs | sí |  |
| `ddp:get` | ddp | compiled_ddp_test.rs,t | sí | pide entradas al hub DDP |
| `ddp:health` | ddp | host.rs | sí |  |
| `ddp:pull` | ddp | host.rs | sí |  |
| `ddp:push` | ddp | host.rs | sí |  |
| `device:action` | device | transpiler.rs | sí |  |
| `embed:stats` | embed | host.rs | sí |  |
| `ext:call` | ext | ext.rs,host.rs | sí | llama a una funcion de una libreria nativa C/C++ ($DEVICE("ext:call","lib:fun",args...)) |
| `ext:info` | ext | ext.rs,host.rs | sí | librerias nativas cargadas |
| `ext:list` | ext | ext.rs,host.rs | sí | manifiesto de una libreria nativa (funciones) |
| `familia:accion` | familia | host.rs,vm.rs | sí |  |
| `fiber:await` | fiber | fiber_await.rs,host.rs | sí |  |
| `fiber:await_all` | fiber | host.rs,vm.rs | sí |  |
| `fiber:bg` | fiber | host.rs,vm.rs | sí |  |
| `file:append` | file | file.rs,host.rs | sí |  |
| `file:borrar` | file | file.rs,host.rs | sí |  |
| `file:escribir` | file | file.rs,host.rs | sí |  |
| `file:exists` | file | file.rs,host.rs | sí |  |
| `file:gpu_download` | file | file.rs,host.rs | sí |  |
| `file:gpu_upload` | file | file.rs,host.rs | sí |  |
| `file:leer` | file | file.rs,host.rs | sí |  |
| `file:leer_json` | file | file.rs,host.rs | sí |  |
| `file:listar` | file | file.rs,host.rs | sí |  |
| `file:size` | file | file.rs,host.rs | sí |  |
| `gpu:download` | gpu | gpu.rs,gpu_device.rs,h | sí |  |
| `gpu:info` | gpu | gpu.rs,gpu_device.rs,h | sí |  |
| `gpu:release` | gpu | gpu.rs,host.rs | sí |  |
| `gpu:run` | gpu | gpu.rs,gpu_device.rs,h | sí |  |
| `gpu:upload` | gpu | gpu.rs,gpu_device.rs,h | sí |  |
| `http:delete` | http | host.rs | sí | petición HTTP DELETE |
| `http:get` | http | ffi.rs,host.rs,transpi | sí | petición HTTP GET |
| `http:head` | http | host.rs | sí | petición HTTP HEAD |
| `http:post` | http | host.rs | sí |  |
| `http:put` | http | host.rs | sí | petición HTTP PUT |
| `hw:battery` | hw | host.rs,hw.rs | sí | estado de batería |
| `hw:list` | hw | host.rs,hw.rs | sí | lista de hardware |
| `hw:net` | hw | host.rs,hw.rs | sí | interfaces de red |
| `hw:rfkill` | hw | host.rs,hw.rs | sí | estado de radios |
| `hw:temp` | hw | host.rs,hw.rs | sí |  |
| `img:info` | img | golden.rs,host.rs | sí | metadatos de una imagen |
| `img:make` | img | host.rs | sí | genera una imagen |
| `img:read` | img | host.rs | sí | lee una imagen |
| `json:count` | json | golden.rs,host.rs | sí | número de elementos de un JSON |
| `json:del` | json | host.rs | sí | borra un campo de un JSON |
| `json:get` | json | golden.rs,host.rs | sí | campo de un JSON |
| `json:set` | json | host.rs | sí | modifica un campo de un JSON (por ruta con puntos/indices) |
| `kem:x25519mlkem768` | kem | handshake.rs | sí |  |
| `lan:anunciar` | lan | host.rs | sí | anuncia el nodo en la LAN |
| `lan:descubrir` | lan | host.rs | sí | descubre nodos en la LAN |
| `lan:ip` | lan | host.rs | sí | IP local del nodo |
| `llm:call` | llm | compiler.rs,golden.rs, | sí | pide una respuesta a un modelo; CEDE el turno (yield) y el host la inyecta |
| `llm:cancel` | llm | host.rs | sí |  |
| `llm:chain` | llm | host.rs | sí |  |
| `llm:fork` | llm | host.rs,transpiler.rs | sí |  |
| `llm:lat` | llm | host.rs | sí | latencia del último modelo |
| `llm:poll` | llm | host.rs | sí | consulta si hay respuesta de un llm:call previo |
| `llm:probe` | llm | vm.rs | sí | comprueba si un proveedor responde |
| `llm:tools` | llm | host.rs,vm.rs | sí |  |
| `mcp:call` | mcp | host.rs,mcp_server.rs | sí |  |
| `mcp:list` | mcp | host.rs | sí |  |
| `mcp:ping` | mcp | host.rs | sí |  |
| `mcp:tools` | mcp | host.rs | sí | catálogo de herramientas MCP |
| `pdb:json` | pdb | host.rs,lib.rs,pdb_jso | sí | lee un global y lo devuelve como JSON escapado por Rust |
| `pdb:jsonarr` | pdb | host.rs,pdb_json.rs | sí | dump de ^NS(i,n) como array JSON |
| `pdb:jsonv` | pdb | host.rs,pdb_json.rs | sí | lee un global como valor JSON (num/bool) sin escapar |
| `py:call` | py | host.rs,pyc.rs | sí | llama a un Python CALIENTE por tarjeta (proceso reutilizado, LUMEN SHM) — $DEVICE("py:call",tarjeta,metodo,query,cuerpo,[timeout]) |
| `py:status` | py | host.rs,pyc.rs | sí | estado de las tarjetas py:call (procesos vivos) |
| `rag:bench` | rag | host.rs | sí | mide el coste de una consulta |
| `rag:docs` | rag | host.rs | sí | lista los documentos del corpus (id, trozos, fecha, estado) |
| `rag:embed` | rag | host.rs,rag_embed.rs | sí | embebe un texto con el modelo local |
| `rag:embed:stats` | rag | host.rs,rag_embed.rs | sí | estado del modelo de embeddings |
| `rag:index:build` | rag | host.rs | sí | construye el índice invertido del corpus |
| `rag:query` | rag | host.rs | sí | busca en el corpus (BM25) y devuelve trozos |
| `rag:search` | rag | host.rs | sí | búsqueda documental (alias de rag:query) |
| `rag:stats` | rag | host.rs | sí | tamaño del corpus: docs y caracteres |
| `search:text` | search | host.rs | sí | búsqueda de texto |
| `search:web` | search | host.rs | sí | búsqueda web |
| `shell:exec` | shell | host.rs,shell.rs | sí | ejecuta un binario del sistema (allowlist ^CONFIG("shell_allow")), con timeout en segundos; @stdin manda el arg por stdin |
| `smith:collect` | smith | host.rs | sí | recoge los parciales de una orquestación |
| `smith:orchestrate` | smith | host.rs,vm.rs | sí |  |
| `smith:poll` | smith | host.rs | sí | estado de una orquestación |
| `smith:status` | smith | host.rs | sí | estado de Smith |
| `smith:stream` | smith | host.rs,vm.rs | sí | orquestación multi-personalidad en streaming |
| `spawn:run` | spawn | spawn.rs | sí |  |
| `sql:exec` | sql | host.rs,sql_device.rs | sí | ejecuta SQL sobre la base del nodo |
| `sql:query` | sql | host.rs,sql_device.rs | sí | consulta SQL y devuelve filas |
| `ssh:exec` | ssh | host.rs,ssh.rs | sí |  |
| `sys:devices` | sys | host.rs | sí | lista de devices disponibles |
| `sys:functions` | sys | host.rs | sí | lista de funciones M disponibles |
| `sys:has` | sys | gpu_device.rs,host.rs, | sí | ¿existe esta capacidad en este host? |
| `sys:mvm` | sys | golden.rs,host.rs | sí | identidad y versión del motor |
| `sys:ps` | sys | golden.rs,host.rs | sí | procesos vivos |
| `sys:stat` | sys | host.rs | sí | estadísticas del proceso |
| `sys:top` | sys | host.rs | sí | consumo por proceso |
| `text:ascii` | text | host.rs | sí | normaliza a ASCII |
| `text:normalize` | text | host.rs | sí | normaliza cadenas |
| `tool:describe` | tool | golden.rs,host.rs | sí | esquema de una herramienta |
| `tool:list` | tool | golden.rs,host.rs | sí | lista de herramientas |
| `user:ask` | user | host.rs,transpiler.rs, | sí | pide una respuesta a una persona; también cede el turno |
| `vec:cos` | vec | embed.rs,host.rs | sí | similitud coseno entre vectores |
| `vec:embed` | vec | embed.rs,host.rs | sí | vector de un texto (ONNX local) |
| `vec:info` | vec | embed.rs,host.rs | sí | modelo y dimensiones |
| `vec:stats` | vec | embed.rs,host.rs | sí | estado del device de vectores |
| `web:fetch` | web | host.rs | sí | descarga una URL y devuelve el contenido |

## Sin documentar, por espacio

