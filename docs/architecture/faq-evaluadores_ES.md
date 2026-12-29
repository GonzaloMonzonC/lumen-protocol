# Preguntas frecuentes de quien evalúa LUMEN

> Existe porque un banco de 25 perfiles reales hizo las preguntas que la
> documentación no contestaba. **Los títulos van escritos como las pregunta la
> gente** (no como las escribiría yo), porque si no, el buscador no las encuentra.
> Lo que no está medido, se dice.

## ¿Cuánto me cuesta al mes? ¿Hay precio por usuario?

**Cero.** El software es MIT: no hay suscripción, ni precio por token, ni por
usuario. El coste es la máquina donde corre (un equipo pequeño basta: el motor es
una librería de ~4 MB y el nodo `lumen-mvm` ~16 MB; la base de datos, un fichero).
Si conectas un modelo externo para redactar, eso se paga aparte; sin red, el motor
decide igual.

## ¿Esto es open source de verdad o es open core?

**Open source de verdad: licencia MIT.** No hay versión de pago con funciones
escondidas ni módulos «pro». Puedes usarlo, cambiarlo y venderlo manteniendo el
aviso de copyright.

## ¿Tenéis algún paper o benchmark público?

Sí, **mediciones publicadas** con fecha y máquina: benchmarks, estado real por
afirmación y estudios de replicación. **No hay artículo en revista con revisión por
pares**, y aquí no se va a decir lo contrario.

## ¿Quién está detrás y desde cuándo?

Lo mantiene **Gonzalo Monzón** (Cadences Lab), con agentes propios participando en
el desarrollo. El historial de commits del repositorio público es la respuesta
fiable a «desde cuándo».

## ¿Los datos salen de mi red en algún momento?

**Solo si tú lo configuras.** El motor no llama a casa. Las dos salidas posibles son
opcionales: el modelo de redacción (si lo conectas) y la replicación a otro nodo (si
la activas). Sin eso, todo se queda en tu máquina.

## ¿Esto es seguro para datos de pacientes? ¿Cumple el RGPD?

Los datos viven en **tu** fichero y el motor no los envía a ningún sitio por sí
mismo; la replicación entre nodos va firmada. Lo que **no** hay es un informe de
cumplimiento ni una figura de encargado del tratamiento: eso se contrata aparte.

## ¿Cómo lo respaldo?

Copiar el fichero de la base de datos **es** el respaldo: ahí está todo el estado. La
réplica a otro nodo es una segunda copia viva. Existe una copia unidireccional (push)
que sube índice y metadatos, nunca el contenido completo.

## ¿Cuánta latencia tiene la decisión? ¿Cuánto tarda en responder?

- **Decisión del motor en el navegador: 11 ms** por ejecución (instancia nueva).
- **Búsqueda en el RAG de un nodo: 5,5 ms con índice** (1.548 ms sin él).
- **Respuesta completa con modelo: 1–2 s** de media con la cadena gratuita. Esa
  espera la pone el modelo, no el motor.

## ¿Cuánto se tarda en implantarlo en un cliente?

**No hay una cifra honesta**: depende de lo que haya que conectar. Lo mínimo es
entender el modelo de ejecución y las rutinas M. Cualquier número de días que no
salga de una implantación real es un adorno.

## ¿Qué necesito saber para mantenerlo?

Leer las rutinas M, mirar el `%DOCTOR` del nodo y tener claro que **las decisiones
son datos**: se cambian en la base, no recompilando orquestación.

## ¿Está listo para producción?

Depende de para qué. **Medido y funcionando:** motor determinista, PDB, RAG,
replicación entre nodos, gateway compatible con OpenAI, MCP y la demo en el
navegador. **No medido o incompleto:** carga con modelos grandes en producción, alta
disponibilidad automática y soporte comercial.

## ¿Se puede meter dentro de una app, de una web o de un robot?

Sí, de tres formas: **wasm** en el navegador o en Node, **binario** en el
dispositivo, o hablando con el nodo por HTTP/MCP. En un robot la decisión es local:
si pierde la nube, sigue decidiendo.

## ¿Puedo hacer un fork y venderlo?

Sí. MIT lo permite, manteniendo el aviso de copyright. No hay cláusula que lo
impida ni obligación de publicar tus cambios.

## ¿Cómo se autentica un nodo? ¿Qué cifrado usáis?

Un nodo se identifica con **clave pública/privada (Ed25519)** y los mensajes entre
nodos se firman: la identidad no es un usuario y contraseña, es una clave. El
transporte usa **QUIC con TLS 1.3** y hay una capa **post-cuántica híbrida** (ML-DSA)
en los enlaces. Para llamadas máquina a máquina hay **HMAC-SHA256**. Todo eso está
en la sección de Seguridad, con el detalle de cada pieza.

## ¿Esto aguanta un ataque de replay?

Sí, hay **anti-replay**: cada mensaje lleva un número de secuencia por nodo (`^MCPSEQ`)
y un mensaje repetido se descarta. Está implementado y probado; no es una intención.

## ¿Habéis auditado el código?

Hay **auditoría propia documentada**: revisión de dependencias contra vulnerabilidades
reales, auditoría de código nativo (`unsafe`, FFI) y pruebas de protocolo. Lo que **no**
hay es una auditoría externa pagada. La diferencia importa y aquí se dice.

## ¿En qué se diferencia de LangChain u otros orquestadores?

No es un orquestador: **no hay un grafo de agentes en código**. En LUMEN una decisión
es una **fila** en la base de datos, y el motor la ejecuta de forma determinista. Eso
significa que el mismo estado da la misma decisión, que se puede comparar entre nodos
con un digest y que no hace falta un runtime de orquestación aparte: el motor **es**
el runtime.

## ¿Se puede migrar lo que tengo en Postgres?

**No hay un importador de Postgres** y decirlo es la respuesta honesta. Lo que sí hay
es una base jerárquica (PDB) a la que se pueden cargar datos por lotes con
herramientas de importación, y una capa SQL. Si tu modelo de datos depende de SQL
complejo, esto no es un reemplazo directo.

## ¿Funciona con catalán o con otros idiomas?

El motor es **agnóstico al idioma**: las rutinas y la base no entienden de lenguas. La
documentación está en español e inglés, y la demo busca en español. Un corpus en
catalán funciona igual si se indexa; lo que no hay es la documentación traducida.

## ¿Me sirve para llevar los pedidos de mi tienda?

Como motor de decisión, sí: pedidos, stock y reglas caben en la base y el motor los
ejecuta sin nube. Lo que **no** es: no es un ERP con pantallas de facturación. Hay
aplicaciones encima (ProjectOS/TPV) que sí lo son.

## ¿Cuántos documentos puede indexar? ¿Puedo meter 30.000?

**Probado con 31.971 documentos** en un nodo (índice en disco, búsqueda en 5,5 ms).
30.000 no es un problema de tamaño: es el orden de magnitud con el que ya se ha
medido. Lo que crece con el corpus es el tiempo de construcción del índice, no la
consulta.

## ¿Qué puertos abre y a dónde llama?

**No abre puertos hacia fuera.** Las salidas son conexiones **salientes** (bridges
HTTP y túneles) y la replicación va por QUIC. En local, el nodo escucha en su puerto
HTTP/MCP (por defecto **8140**; con `--port` se cambia) y nada más. Sin configurar
un túnel, no hay nada expuesto a internet.

## ¿Corre en Windows? ¿Y en un servidor viejo?

**Sí a las dos.** Se desarrolla en Windows y compila para x86_64 e i686; el motor es
**~4 MB** (el nodo `lumen-mvm`, ~16 MB) y la base de datos es un fichero, así que un
servidor modesto sirve.
En ARM (armv7) también compila: se ha usado en una NAS.

## ¿Cuántos usuarios tenéis?

**No hay una cifra pública**, y no se va a inventar. El proyecto está en fase de
desarrollo activo con usuarios técnicos; las métricas que se publican son de
rendimiento, no de audiencia.

## ¿Tenéis documentación decente?

Sí, y es **verificable**: 148 documentos publicados, con buscador, mapa canónico,
versión en inglés de lo importante y esta misma FAQ. Cada afirmación técnica enlaza
al documento que la sostiene; lo que no está medido, se dice.
