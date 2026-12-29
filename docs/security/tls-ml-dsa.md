# TLS with ML-DSA certificate — spike and status

English translation of [tls-ml-dsa_ES.md](tls-ml-dsa_ES.md).

Date: 2026-12-04 · Scope: `lumen-protocol/implementations/rust` · Status: **spike integrated into the QUIC path**.

## Result

TLS 1.3 can be done with:

- **key exchange** `X25519MLKEM768` (aws-lc-rs);
- **self-signed X.509 certificate with ML-DSA-65 signature**;
- **ML-DSA-65 server key** for `CertificateVerify`;
- client with pin or with `insecure_client_config` (development only).

Real spike test (rustls 0.23, `x509-cert 0.3.1`, `ml-dsa 0.1.2`):

```text
certificado ML-DSA: 5489 bytes; clave privada PKCS8: 54 bytes
TLS OK: version=Some(TLSv1_3) grupo=Some(X25519MLKEM768) cipher=Some(TLS13_AES_256_GCM_SHA384)
```

The same harness with ECDSA served to rule out the TLS loop. The initial spike failure was ours:
the server flight arrives in three TLS records and only the first one was delivered to the client.

## Changes in the repo

- `src/quic.rs::generate_self_signed_cert` generates a **v3 self-signed certificate with ML-DSA-65**
  using `x509-cert` + `ml-dsa`.
- `SkipCertVerifier` advertises `ML_DSA_65` among its schemes; otherwise the client does not offer
  the scheme and the server cannot authenticate with an ML-DSA key/certificate.
- `PinnedVerifier` already used all the provider's schemes (`aws-lc-rs`), including ML-DSA.
- `rcgen` is no longer used in the TLS path.
- Tests: `lumen` lib with `quic` **191/191**, `quic_e2e` 1/1.

## Limits (important)

1. **There is no PKI.** The certificate is self-signed; there is no CA, trust chain, managed
   `not_after`, or TLS revocation. The client trusts by **SHA-256 pin** or through the LUMEN layer
   (`insecure_client_config` + application-level ML-DSA auth).
2. **It is not a public certificate.** Browsers/public CAs do not accept ML-DSA yet.
   A public endpoint would need an ML-DSA X.509 chain, trust distribution, and
   rotation; it is a PKI project, not a change to `cert generation`.
3. **Size:** ~5.5 KB certificate and ~3.3 KB ML-DSA signature per TLS flight; the handshake
   still fits comfortably in QUIC, but it is not free.
4. **The pin covers the entire certificate.** Changing the certificate (rotation) forces
   updating the pin; the certificate has no usable SAN for name validation.

## Decision

For the current LUMEN fleet, the **hybrid KEM + application-level ML-DSA auth + pin** already covers the
threat model. The ML-DSA TLS certificate closes certificate signing at the edge, but it
**does not replace** a PKI. It must not be sold as “public post-quantum TLS” until there is a
chain and distributed trust.

## Quantum agent

The Quantum agent (`lumen-mcp-quantum`, `⚛️ Cuántica` panel of cadences.app) has ~80 daily findings
on **QEC, hardware, and noise characterization**. Matches for “TLS” in its reports are
*two-level systems* (noise defects), not Transport Layer Security; there is no directly usable
PQC/X.509 research. It can track a PQC line if it is assigned as a topic (NIST PQC, ML-DSA,
post-quantum X.509, QKD), but today it provides no evidence for this spike.
