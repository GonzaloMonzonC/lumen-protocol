# Protocolo y ledger

> Transporte, replicación DDP, hechos firmados, pruebas Merkle, split-brain y comportamiento de flota.

[English](README.md) · [Índice global de documentación](../INDEX_ES.md)

## Documentos

| Documento | Contenido | Idioma |
|---|---|---|
| [CABLEADO-RECONVERGENCIA.md](CABLEADO-RECONVERGENCIA.md) | Wiring — the four pieces now talk to each other | EN |
| [CABLEADO-RECONVERGENCIA_ES.md](CABLEADO-RECONVERGENCIA_ES.md) | Cableado — las cuatro piezas ahora se llaman | ES |
| [CIERRE-RECONVERGENCIA.md](CIERRE-RECONVERGENCIA.md) | Closing reconvergence — and the bug that appeared while closing it | EN |
| [CIERRE-RECONVERGENCIA_ES.md](CIERRE-RECONVERGENCIA_ES.md) | Cierre de la reconvergencia — y el bug que apareció al cerrarla | ES |
| [CONSULTA-zalo-lisa-transporte.md](CONSULTA-zalo-lisa-transporte.md) | Query to Zalo and Lisa — canonical format and transport between nodes | EN |
| [CONSULTA-zalo-lisa-transporte_ES.md](CONSULTA-zalo-lisa-transporte_ES.md) | Consulta a Zalo y Lisa — formato canónico y transporte entre nodos | ES |
| [COTA-DE-EPOCH.md](COTA-DE-EPOCH.md) | Epoch quota — what custody alone cannot stop | EN |
| [COTA-DE-EPOCH_ES.md](COTA-DE-EPOCH_ES.md) | Cota de epoch — lo que la custodia sola no puede parar | ES |
| [DDP-BARCO-CODIGO-REAL.md](DDP-BARCO-CODIGO-REAL.md) | Fact replication — boat profile in real code | EN |
| [DDP-BARCO-CODIGO-REAL_ES.md](DDP-BARCO-CODIGO-REAL_ES.md) | Replicación de hechos — perfil de barco en código real | ES |
| [DDP-CONFIGURABLE-PERFILES.md](DDP-CONFIGURABLE-PERFILES.md) | Configurable DDP — profiles and scenario bench | EN |
| [DDP-CONFIGURABLE-PERFILES_ES.md](DDP-CONFIGURABLE-PERFILES_ES.md) | DDP configurable — perfiles y banco de escenarios | ES |
| [DDP-EPOCH-CUSTODIA.md](DDP-EPOCH-CUSTODIA.md) | Chain of custody of the epoch | EN |
| [DDP-EPOCH-CUSTODIA_ES.md](DDP-EPOCH-CUSTODIA_ES.md) | Cadena de custodia del epoch | ES |
| [DDP-FLOTA-E2E.md](DDP-FLOTA-E2E.md) | DDP end to end — fleet verification | EN |
| [DDP-FLOTA-E2E_ES.md](DDP-FLOTA-E2E_ES.md) | DDP de punta a punta — verificación de flota | ES |
| [DDP-INDICE_ES.md](DDP-INDICE_ES.md) | DDP de hechos — índice | ES |
| [DDP-INDICE.md](DDP-INDICE.md) | DDP of facts — index | EN |
| [DDP-LUMEN-SPEC.md](DDP-LUMEN-SPEC.md) | DDP de LUMEN — especificación | ES |
| [DDP-QUIC-E2E.md](DDP-QUIC-E2E.md) | DDP over real QUIC — verified | EN |
| [DDP-QUIC-E2E_ES.md](DDP-QUIC-E2E_ES.md) | DDP sobre QUIC real — verificado | ES |
| [DDP-SPLIT-BRAIN-DISENO.md](DDP-SPLIT-BRAIN-DISENO.md) | Split-brain — design | EN |
| [DDP-SPLIT-BRAIN-DISENO_ES.md](DDP-SPLIT-BRAIN-DISENO_ES.md) | Split-brain — diseño | ES |
| [DDP_LLM_ACCESS.md](DDP_LLM_ACCESS.md) | DDP API — Routines + Data Access for LLMs | EN |
| [DEVICE-mcp-run.md](DEVICE-mcp-run.md) | `$DEVICE("mcp:run")` — running a routine on another node, with proof | EN |
| [DEVICE-mcp-run_ES.md](DEVICE-mcp-run_ES.md) | `$DEVICE("mcp:run")` — ejecutar una rutina en otro nodo, con prueba | ES |
| [DEVICES-CATALOGO.md](DEVICES-CATALOGO.md) | Device catalogue of the engine | EN |
| [DEVICES-CATALOGO_ES.md](DEVICES-CATALOGO_ES.md) | Catálogo de devices del motor | ES |
| [DEVICES-NUEVOS-2026-12.md](DEVICES-NUEVOS-2026-12.md) | New devices (December 2026) | EN |
| [DEVICES-NUEVOS-2026-12_ES.md](DEVICES-NUEVOS-2026-12_ES.md) | Devices nuevos (diciembre 2026) | ES |
| [DEVICES-PLANTILLA.md](DEVICES-PLANTILLA.md) | Template for documenting a device | EN |
| [DEVICES-PLANTILLA_ES.md](DEVICES-PLANTILLA_ES.md) | Plantilla de documentación de un device | ES |
| [DIGEST-RECALCULABLE.md](DIGEST-RECALCULABLE.md) | Recalculable digest — detecting that two replicas materialised differently | EN |
| [DIGEST-RECALCULABLE_ES.md](DIGEST-RECALCULABLE_ES.md) | Digest recalculable — detectar que dos réplicas materializaron distinto | ES |
| [FLOTA-EN-RECEPCION.md](FLOTA-EN-RECEPCION.md) | Fleet verification at the hub reception | EN |
| [FLOTA-EN-RECEPCION_ES.md](FLOTA-EN-RECEPCION_ES.md) | Verificación de flota en la recepción del hub | ES |
| [FLOTA-REPLICANDO.md](FLOTA-REPLICANDO.md) | Fleet replicating — boats that write and converge on a hub | EN |
| [FLOTA-REPLICANDO_ES.md](FLOTA-REPLICANDO_ES.md) | Flota replicando — barcos que escriben y convergen en un hub | ES |
| [HECHO-DE-CONFLICTO.md](HECHO-DE-CONFLICTO.md) | Conflict fact — from in-memory detection to persistent evidence | EN |
| [HECHO-DE-CONFLICTO_ES.md](HECHO-DE-CONFLICTO_ES.md) | Hecho de conflicto — de detección en memoria a evidencia persistente | ES |
| [LEDGER.md](LEDGER.md) | The LUMEN ledger — facts that can be proven | EN |
| [lumen-universal-protocol-strategy.md](lumen-universal-protocol-strategy.md) | LUMEN Universal Protocol Strategy | EN |
| [MERKLE-PRUEBA-INCLUSION.md](MERKLE-PRUEBA-INCLUSION.md) | Inclusion proof (Merkle) — proving a fact without handing over the record | EN |
| [MERKLE-PRUEBA-INCLUSION_ES.md](MERKLE-PRUEBA-INCLUSION_ES.md) | Prueba de inclusión (Merkle) — demostrar un hecho sin entregar el registro | ES |
| [NODO-REAL-FLOTA-E2E.md](NODO-REAL-FLOTA-E2E.md) | The real node verifies the fleet end to end | EN |
| [NODO-REAL-FLOTA-E2E_ES.md](NODO-REAL-FLOTA-E2E_ES.md) | El nodo real verifica flota de punta a punta | ES |
| [PARTICION-DIAGNOSTICO.md](PARTICION-DIAGNOSTICO.md) | Partition and reconvergence: real state | EN |
| [PARTICION-DIAGNOSTICO_ES.md](PARTICION-DIAGNOSTICO_ES.md) | Partición y reconvergencia: estado real | ES |
| [PROPUESTA-transporte-entre-nodos.md](PROPUESTA-transporte-entre-nodos.md) | Proposal — transport between LUMEN nodes (not plain HTTP) | EN |
| [PROPUESTA-transporte-entre-nodos_ES.md](PROPUESTA-transporte-entre-nodos_ES.md) | Propuesta — transporte entre nodos LUMEN (no HTTP pelado) | ES |
| [RECONVERGENCIA-DISENO.md](RECONVERGENCIA-DISENO.md) | Split-brain reconvergence — design | EN |
| [RECONVERGENCIA-DISENO_ES.md](RECONVERGENCIA-DISENO_ES.md) | Reconvergencia del split-brain — diseño | ES |
| [REVISION-cadena-decisiones.md](REVISION-cadena-decisiones.md) | Review of the decision chain — Poli, Astrid, Smith and Zalo | EN |
| [REVISION-cadena-decisiones_ES.md](REVISION-cadena-decisiones_ES.md) | Revisión de la cadena de decisiones — Poli, Astrid, Smith y Zalo | ES |
| [TIPADO-DE-HECHOS.md](TIPADO-DE-HECHOS.md) | Typed facts — the piece that makes reconvergence real | EN |
| [TIPADO-DE-HECHOS_ES.md](TIPADO-DE-HECHOS_ES.md) | Tipado de hechos — la pieza que hace real la reconvergencia | ES |
