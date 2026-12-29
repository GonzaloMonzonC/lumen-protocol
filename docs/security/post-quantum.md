# Post-quantum cryptography in LUMEN

**Status:** 2026-12-04 · `main` · Scope: `implementations/rust` + `lumen-nodo`

[English](#english) · [Español](#español)

---

## English

### Short version

LUMEN is **not** waiting for a future migration to add post-quantum cryptography. The paths that
carry traffic and protect facts are already **hybrid**:

| Path | What is deployed | Status |
|---|---|---|
| Authenticated LUMEN handshake | **X25519 + ML-KEM-768** (FIPS 203) for key agreement; **Ed25519 + ML-DSA-65** (FIPS 204) for authentication | ✅ Implemented |
| QUIC / TLS 1.3 | **X25519MLKEM768** key exchange; **ML-DSA-65** certificate and server key | ✅ Implemented, **self-signed + pin** |
| Every signed sample | Ed25519 + **ML-DSA-65** | ✅ Implemented |
| Block seals and signed facts | **ML-DSA-65** | ✅ Implemented |
| Fleet certificate v2 | Ed25519 + **ML-DSA-65** issued by the fleet root | ✅ Implemented |
| Fleet revocation | `^FLOTA(...,"revocado")`, applied on reload/startup | ✅ Implemented, no CRL |
| DDP / Python HMAC | HMAC-SHA256 with timestamp + nonce freshness | ⚠️ Symmetric only (Grover margin), not asymmetric PQC |

“Hybrid” means both primitives must agree. If X25519 or ML-KEM-768 falls, the other still protects
the session; the same applies to Ed25519 and ML-DSA-65. A peer configured to require ML-DSA
**does not silently downgrade** to Ed25519-only.

### What is actually protected

- **Session confidentiality:** the application handshake derives its key from
  `HKDF-SHA256(X25519 secret || ML-KEM-768 secret)`. The transcript also includes the KEM material,
  so an attacker cannot swap it while keeping the signature valid.
- **Peer authentication:** the canonical transcript is signed with Ed25519 **and** ML-DSA-65. The
  verifier requires both signatures when the peer is configured for hybrid authentication.
- **Data provenance:** samples, block seals and signed facts carry ML-DSA-65 signatures. A node can
  receive a fact, verify the writer's signature against the fleet root, and reject a v1 certificate
  when a v2 root is configured.
- **Fleet identity:** fleet certificates use `LUMEN-FLOTA/v2|...|firma_ed25519|firma_ml_dsa`.
  A fleet with `raiz_armador_ml_dsa` configured rejects v1 certificates; there is no downgrade.
- **External TLS:** `X25519MLKEM768` is the preferred key-exchange group in QUIC/TLS 1.3 and the
  certificate is signed with ML-DSA-65.

### What is not deployed yet — read this before claiming "PQC TLS"

1. **There is no public X.509 PKI.** The TLS certificate is **self-signed**. There is no CA chain,
   public trust distribution, usable SAN policy, managed `not_after`, or TLS revocation. Clients
   trust it by **SHA-256 pin** or rely on the LUMEN application authentication layer.
2. **It is not a browser certificate.** Public CAs and browsers do not yet accept this ML-DSA
   certificate path. Do not call it “public post-quantum TLS”.
3. **Fleet revocation is not a CRL.** Revocation takes effect on the next reload/startup and does
   not terminate connections that are already open.
4. **DDP/HMAC is symmetric.** HMAC-SHA256 with a nonce cache gives replay protection and a Grover
   margin, but it is not an asymmetric post-quantum signature. The nonce cache is per process;
   multiple workers do not share it.
5. **No PQC encryption-at-rest claim.** The PQC work covers the channel and signatures. It does not
   turn PDB files into a PQC-encrypted vault; disk-level protection is a separate concern.
6. **No SLH-DSA/Falcon fallback.** ML-DSA is the only post-quantum signature in use. If the
   lattice assumption is a concern, a hash-based backup signature is future work.
7. **No native ARM performance numbers.** ARM targets are cross-built and tested under QEMU. That
   proves compatibility, not throughput.

### Verification

Run from `implementations/rust`:

```bash
# Root crate, including QUIC/TLS and hybrid handshake
cargo test --features quic --lib

# Real TCP end-to-end: hybrid KEM + Ed25519/ML-DSA authentication
cargo test --test secure_e2e

# Node, samples, seals, fleet certificates and lifecycle
cd lumen-nodo
cargo test --lib -j 1
```

The counts move with the code. The relevant tests are
`tests/secure_e2e.rs`, `lumen-nodo/tests/auth_nodo_e2e.rs`, `lumen-nodo/tests/flota_multinodo.rs`
and the unit tests in `src/handshake.rs`, `src/kem.rs` and `src/quic.rs` (TLS group and ML-DSA
certificate).

### Main code paths

- `src/kem.rs` — ML-KEM-768 and the hybrid derivation.
- `src/handshake.rs` — hybrid KEM + Ed25519/ML-DSA transcript, no-downgrade rules.
- `src/quic.rs` — `X25519MLKEM768` provider, ML-DSA-65 self-signed certificate.
- `lumen-nodo/src/cadena.rs` — signed samples, chain and block seals.
- `lumen-nodo/src/identidad.rs` — fleet root, certificates v1/v2 and lifecycle.
- `lumen-nodo/src/hechos_wire.rs` / `hechos_store.rs` — signed fact seals and compatibility.
- `docs/security/tls-ml-dsa_ES.md` — TLS spike, certificate sizes and PKI limits.

### Design decisions

- **Hybrid, not replacement:** classic and post-quantum primitives run together during the
  migration; neither is trusted alone.
- **Transcript binding:** ephemeral keys, KEM material and identities are all signed, so a captured
  signature cannot be moved to another session.
- **Fail closed:** when ML-DSA is required, a peer without it is rejected. Compatibility exists only
  where the operator did not require ML-DSA.
- **One master seed:** existing Ed25519 identities stay stable; ML-DSA-65 is derived with HKDF from
  the same seed, with a dedicated domain separator.
- **Pin now, PKI later:** pinning is the correct trust model for the current private fleet. A public
  PKI is a separate project, not a certificate-generation tweak.

### What not to claim

- ❌ “LUMEN is fully post-quantum.” It uses hybrid PQC on the protected paths, with explicit gaps.
- ❌ “LUMEN has public post-quantum TLS.” The certificate is self-signed and pin-based.
- ❌ “Quantum randomness is PQC.” A quantum random seed (for example, Tuna-17) is good entropy; it
  is not a post-quantum algorithm.
- ❌ “The fleet is revocable in real time.” Revocation is a stored state applied on reload.

### Recommended next work

1. Build an ML-DSA X.509 chain: CA, SAN policy, trust distribution, rotation, expiry and CRL/OCSP.
2. Add active revocation/disconnect and a shared replay cache for multi-worker DDP.
3. Decide whether a hash-based signature (SLH-DSA) is needed as a second family.
4. Measure ML-DSA and ML-KEM on native ARM hardware when it is available.
5. Document the at-rest threat model separately from the channel/signature model.

---

## Español

### Versión corta

LUMEN **no** espera a una migración futura para incorporar criptografía post-cuántica. Los caminos
que transportan tráfico y protegen hechos ya son **híbridos**:

| Camino | Qué hay desplegado | Estado |
|---|---|---|
| Handshake autenticado de LUMEN | **X25519 + ML-KEM-768** (FIPS 203) para el acuerdo de claves; **Ed25519 + ML-DSA-65** (FIPS 204) para autenticación | ✅ Implementado |
| QUIC / TLS 1.3 | Intercambio **X25519MLKEM768**; certificado y clave de servidor **ML-DSA-65** | ✅ Implementado, **autofirmado + pin** |
| Cada muestra firmada | Ed25519 + **ML-DSA-65** | ✅ Implementado |
| Sellos de bloque y hechos firmados | **ML-DSA-65** | ✅ Implementado |
| Certificado de flota v2 | Ed25519 + **ML-DSA-65** emitido por la raíz de flota | ✅ Implementado |
| Revocación de flota | `^FLOTA(...,"revocado")`, aplicada al recargar/arrancar | ✅ Implementado, sin CRL |
| DDP / HMAC en Python | HMAC-SHA256 con frescura de timestamp + nonce | ⚠️ Solo simétrico (margen Grover), no PQC asimétrico |

“Híbrido” significa que ambos primitivos tienen que coincidir. Si cae X25519 o ML-KEM-768, el otro
sigue protegiendo la sesión; lo mismo pasa con Ed25519 y ML-DSA-65. Un peer configurado para exigir
ML-DSA **no degrada en silencio** a Ed25519.

### Qué está protegido de verdad

- **Confidencialidad de sesión:** el handshake de aplicación deriva la clave de
  `HKDF-SHA256(secreto X25519 || secreto ML-KEM-768)`. El transcript incluye el material KEM, así
  que un atacante no puede sustituirlo manteniendo la firma válida.
- **Autenticación del peer:** el transcript canónico se firma con Ed25519 **y** ML-DSA-65. El
  verificador exige ambas firmas cuando el peer está configurado en modo híbrido.
- **Procedencia del dato:** las muestras, los sellos de bloque y los hechos firmados llevan firma
  ML-DSA-65. Un nodo puede recibir un hecho, verificar la firma del escritor contra la raíz de flota
  y rechazar un certificado v1 cuando hay una raíz v2 configurada.
- **Identidad de flota:** los certificados usan
  `LUMEN-FLOTA/v2|...|firma_ed25519|firma_ml_dsa`. Una flota con `raiz_armador_ml_dsa` configurada
  rechaza certificados v1; no hay downgrade.
- **TLS externo:** `X25519MLKEM768` es el grupo preferido en QUIC/TLS 1.3 y el certificado está
  firmado con ML-DSA-65.

### Qué NO está desplegado — leer antes de decir “TLS PQC”

1. **No hay PKI X.509 pública.** El certificado TLS es **autofirmado**. No hay CA, cadena de
   confianza pública, política de SAN, `not_after` gestionado ni revocación TLS. El cliente confía
   por **pin SHA-256** o se apoya en la autenticación de aplicación de LUMEN.
2. **No es un certificado para navegadores.** Las CA públicas y los navegadores todavía no aceptan
   este camino ML-DSA. No llamarlo “TLS público post-cuántico”.
3. **La revocación de flota no es una CRL.** Se aplica al siguiente recargar/arrancar y no corta
   conexiones ya abiertas.
4. **DDP/HMAC es simétrico.** HMAC-SHA256 con caché de nonces da protección de replay y margen
   Grover, pero no es una firma post-cuántica asimétrica. La caché es por proceso; varios workers
   no la comparten.
5. **No hay una afirmación de cifrado PQC en reposo.** El trabajo PQC cubre el canal y las firmas.
   No convierte los ficheros PDB en una caja fuerte cifrada con PQC; la protección del disco es otro
   problema.
6. **No hay respaldo SLH-DSA/Falcon.** ML-DSA es la única firma post-cuántica en uso. Si preocupa la
   hipótesis de retículos, una firma hash-based de respaldo es trabajo futuro.
7. **No hay cifras nativas de ARM.** Los targets ARM se compilan en cross-build y se prueban bajo
   QEMU. Eso demuestra compatibilidad, no rendimiento.

### Verificación

Desde `implementations/rust`:

```bash
# Crate raíz, con QUIC/TLS y handshake híbrido
cargo test --features quic --lib

# TCP real: KEM híbrido + autenticación Ed25519/ML-DSA
cargo test --test secure_e2e

# Nodo, muestras, sellos, certificados de flota y ciclo de vida
cd lumen-nodo
cargo test --lib -j 1
```

Los números cambian con el código. Los tests relevantes son `tests/secure_e2e.rs`,
`lumen-nodo/tests/auth_nodo_e2e.rs`, `lumen-nodo/tests/flota_multinodo.rs` y los tests unitarios de
`src/handshake.rs`, `src/kem.rs` y `src/quic.rs` (grupo TLS y certificado ML-DSA).

### Rutas principales

- `src/kem.rs` — ML-KEM-768 y derivación híbrida.
- `src/handshake.rs` — transcript híbrido KEM + Ed25519/ML-DSA, reglas sin downgrade.
- `src/quic.rs` — provider `X25519MLKEM768`, certificado ML-DSA-65 autofirmado.
- `lumen-nodo/src/cadena.rs` — muestras firmadas, cadena y sellos de bloque.
- `lumen-nodo/src/identidad.rs` — raíz de flota, certificados v1/v2 y ciclo de vida.
- `lumen-nodo/src/hechos_wire.rs` / `hechos_store.rs` — sellos de hechos y compatibilidad.
- `docs/security/tls-ml-dsa_ES.md` — spike TLS, tamaños de certificado y límites de PKI.

### Decisiones de diseño

- **Híbrido, no sustitución:** los primitivos clásicos y post-cuánticos conviven durante la
  migración; no se confía en uno solo.
- **Transcript atado:** claves efímeras, material KEM e identidades van firmados, así que una firma
  capturada no se puede mover a otra sesión.
- **Fail closed:** cuando ML-DSA es obligatorio, un peer sin él se rechaza. La compatibilidad existe
  solo donde el operador no exigió ML-DSA.
- **Una sola semilla maestra:** las identidades Ed25519 existentes se mantienen; ML-DSA-65 se
  deriva con HKDF de la misma semilla y un separador de dominio propio.
- **Pin ahora, PKI después:** el pin es el modelo de confianza correcto para la flota privada actual.
  Una PKI pública es un proyecto separado, no un retoque de generación de certificados.

### Qué no se debe afirmar

- ❌ “LUMEN es completamente post-cuántico.” Usa PQC híbrida en los caminos protegidos, con huecos
  explícitos.
- ❌ “LUMEN tiene TLS público post-cuántico.” El certificado es autofirmado y va por pin.
- ❌ “El azar cuántico es PQC.” Una semilla de azar cuántico (por ejemplo, Tuna-17) es buena
  entropía; no es un algoritmo post-cuántico.
- ❌ “La flota se revoca en tiempo real.” La revocación es un estado almacenado que se aplica al
  recargar.

### Siguiente trabajo recomendado

1. Construir una cadena X.509 ML-DSA: CA, política de SAN, distribución de confianza, rotación,
   expiración y CRL/OCSP.
2. Añadir revocación activa/desconexión y una caché de replay compartida para DDP multi-worker.
3. Decidir si hace falta una firma hash-based (SLH-DSA) como segunda familia.
4. Medir ML-DSA y ML-KEM en ARM nativo cuando haya hardware.
5. Documentar el modelo de amenaza en reposo separado del modelo de canal/firma.
