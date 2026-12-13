# Preguntas frecuentes de quien evalúa LUMEN

> Existe porque un banco de 25 perfiles reales hizo las preguntas que la
> documentación no contestaba. **Los títulos van escritos como las pregunta la
> gente** (no como las escribiría yo), porque si no, el buscador no las encuentra.
> Lo que no está medido, se dice.

## ¿Cuánto me cuesta al mes? ¿Hay precio por usuario?

**Cero.** El software es MIT: no hay suscripción, ni precio por token, ni por
usuario. El coste es la máquina donde corre (un equipo pequeño basta: binario de
~4 MB y la base de datos en un fichero). Si conectas un modelo externo para
redactar, eso se paga aparte; sin red, el motor decide igual.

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
