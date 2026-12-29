# TLS con certificado ML-DSA — spike y estado

Fecha: 2026-12-04 · Ámbito: `lumen-protocol/implementations/rust` · Estado: **spike integrado en el camino QUIC**.

## Resultado

Se puede hacer TLS 1.3 con:

- **intercambio de claves** `X25519MLKEM768` (aws-lc-rs);
- **certificado X.509 autofirmado con firma ML-DSA-65**;
- **clave de servidor ML-DSA-65** para `CertificateVerify`;
- cliente con pin o con `insecure_client_config` (solo desarrollo).

Prueba real del spike (rustls 0.23, `x509-cert 0.3.1`, `ml-dsa 0.1.2`):

```text
certificado ML-DSA: 5489 bytes; clave privada PKCS8: 54 bytes
TLS OK: version=Some(TLSv1_3) grupo=Some(X25519MLKEM768) cipher=Some(TLS13_AES_256_GCM_SHA384)
```

El mismo arnés con ECDSA servía para descartar el bucle TLS. El fallo inicial del spike era nuestro:
el vuelo del servidor viene en tres records TLS y solo se entregaba el primero al cliente.

## Cambios en el repo

- `src/quic.rs::generate_self_signed_cert` genera un certificado **v3 autofirmado con ML-DSA-65**
  usando `x509-cert` + `ml-dsa`.
- `SkipCertVerifier` anuncia `ML_DSA_65` entre sus esquemas; si no, el cliente no ofrece el
  esquema y el servidor no puede autenticarse con una clave/certificado ML-DSA.
- `PinnedVerifier` ya usaba todos los esquemas del provider (`aws-lc-rs`), incluidos ML-DSA.
- `rcgen` deja de usarse en el camino TLS.
- Tests: `lumen` lib con `quic` **191/191**, `quic_e2e` 1/1.

## Límites (importantes)

1. **No hay PKI.** El certificado es autofirmado; no hay CA, cadena de confianza, `not_after`
   gestionado ni revocación TLS. El cliente confía por **pin SHA-256** o por la capa LUMEN
   (`insecure_client_config` + auth ML-DSA de aplicación).
2. **No es un certificado público.** Los navegadores/CA públicas no aceptan ML-DSA todavía.
   Para un endpoint público haría falta una cadena X.509 ML-DSA, distribución de confianza y
   rotación; es un proyecto de PKI, no un cambio de `cert generation`.
3. **Tamaño:** ~5,5 KB de certificado y ~3,3 KB de firma ML-DSA por vuelo TLS; el handshake
   sigue entrando de sobra en QUIC, pero no es gratis.
4. **El pin cubre el certificado completo.** Cambiar el certificado (rotación) obliga a
   actualizar el pin; el certificado no tiene SAN utilizable para validación de nombre.

## Decisión

Para la flota LUMEN actual, el **KEM híbrido + auth ML-DSA de aplicación + pin** ya cubre el
modelo de amenaza. El certificado TLS ML-DSA cierra la firma del certificado en el borde, pero
**no sustituye** a una PKI. No se debe vender como “TLS público post-cuántico” hasta tener
cadena y confianza distribuidas.

## Agente Quantum

El agente Quantum (`lumen-mcp-quantum`, panel `⚛️ Cuántica` de cadences.app) tiene ~80 hallazgos
diarios de **QEC, hardware y caracterización de ruido**. Las coincidencias con “TLS” en sus
informes son *two-level systems* (defectos de ruido), no Transport Layer Security; no hay
investigación PQC/X.509 directamente aprovechable. Sí puede rastrear una línea PQC si se le
asigna como tema (NIST PQC, ML-DSA, X.509 post-cuántico, QKD), pero hoy no aporta evidencia
para este spike.
