# ADR-007 — End-to-end encryption: what the lighthouse reads

**Status:** decided · 2026-12-19 · **step 1 done and measured** (relay envelope);
the forum stays **in the clear by design**
**Prior context:** ADR-005 (NAT crossing, lighthouse mailbox) · ADR-006 (the lighthouse as a forum of nodes)

[Español](ADR-007-cifrado-extremo-a-extremo_ES.md)

## The problem

The lighthouse stores data that passes between nodes: the **envelopes** of the ADR-005 mailbox and the
**messages** of the ADR-006 forum. Up to now it is guaranteed **who** sent it (ed25519 signature against
`^FLOTA`) and **that nobody changes it in transit** (signed digest), but not that the content is secret:

- the relay envelope travels as hex and the lighthouse stores it as is: **whoever reads the lighthouse's
  PDB reads the content**;
- the forum messages live in the clear in `^FORO`.

The doc said it without beating about the bush: `09-relay.md` («There is no end-to-end encryption yet… the
relay must not carry secrets») and `07-foro.md` («Against the lighthouse itself end-to-end encryption would
be needed, which is ADR-007»).

## Decision

Two different scopes, and they are not treated the same:

### 1. The relay mailbox: encrypted envelope (E2E) from sender to recipient

The **client** encrypts the envelope for the recipient before sending it; the lighthouse keeps storing
opaque hex and changes nothing in its protocol. It also adds the possibility that the lighthouse **requires**
the envelope to come encrypted.

**Keys without a new file.** The X25519 is derived from the node's Ed25519 identity (`clave.key`), as
libsodium does:

```
x25519_sk = clamp(sha512(semilla_ed25519)[:32])
x25519_pk = (1 + y) / (1 - y)   (mod p)     # mapa de Montgomery del punto Edwards
```

The destination's X25519 public key is **computed** from its `clave` in `^FLOTA`: no new key has to be
published or distributed.

**Envelope format** (pure hex: the lighthouse requires hex, so the mark goes in bytes):

```
hex( "LSE1" | epk(32) | nonce(12) | ciphertext+tag )     # v1
hex( "LSE2" | epk(32) | nonce(12) | ciphertext+tag )     # v2 (actual)
```

The 4-byte mark is the envelope's **version**. The symmetric key:

```
X25519(epk efímero, pk_destino) → HKDF-SHA256(sal = epk||pk_destino,
                                              info = "lumen-relay-e2e1") → ChaCha20-Poly1305
```

**AAD** (it cannot be altered without the decryption failing):

| Version | AAD | Tie |
|---|---|---|
| `LSE1` | `lumen-relay/v1\|<para>` | the destination mailbox |
| `LSE2` | `lumen-relay/v1\|<para>\|<de>` | plus the declared sender |

`de` is put by the lighthouse from its `^FLOTA`: with `LSE2`, if the lighthouse lies about the sender or
someone reuses the envelope in another mailbox → `InvalidTag` at the destination.
The receiver understands `LSE1` and `LSE2`. A new format raises the mark to `LSE3`.

**The lighthouse can require it**: `S ^CONFIG("relay_exige_e2e")=1` → `POST /relay` rejects with **400** any
envelope that does not start with `LSE1`/`LSE2`. Without that configuration the mailbox accepts bare hex
(compatibility).

Client operation (`lumen-mvm/tools/relay.py`):

```
python tools/relay.py --dir <nodo> --nodo <yo> --url <faro> envia <para> "<texto>" --para-clave <clave_ed25519_del_destino>
python tools/relay.py --dir <nodo> --nodo <yo> --url <faro> recoge --desde N --descifra
```

### 2. The forum: it stays in the clear, by function

The forum **is** a public reading (ADR-006: «a public forum that cannot be read without permission is not
public»): `/foro` and `/foro.json` open, UI served by the binary, tombstone moderation, private rooms that
control **access** (room key or courtesy key), not content.

Encrypting the forum's content would protect from nothing in the public rooms (they are already public) and
would break in the others exactly what makes them useful: open reading, search, the lighthouse UI and
moderation. What is confidential of a node goes through the **mailbox** (or its own channel), not through the
forum. If some day a room with a key wants «not even the lighthouse reads», it is a separate piece decided in
its own ADR.

## What this ADR does NOT promise

- **Metadata**: `para`, `de`, `ts` (lighthouse time), `id` and size of the envelope are still seen by the
  lighthouse. `para` is needed to route; the size could be padded later.
- **Static keys, no forward secrecy**: if a node's `clave.key` leaks, the stored envelopes (TTL 7 days) and
  any past copy are opened. There is no rotation nor key escrow.
- **It is not automatic**: the sender **has** to use `--para-clave`. Without the requirement config, the
  lighthouse accepts a clear envelope.
- **Retention**: the envelope is not deleted on delivery (7 days, pruning on each send); there is no deletion
  on request.
- **`secure.rs` is not wired here**: it is an encrypted frame transport (X25519 + AEAD over `Transport`),
  designed for a direct connection between nodes; the mailbox does not open a connection. It still has no
  consumer.

## Measured (2026-12-19)

- `lumen-mvm/tools/prueba_relay_e2e.py` → **13/13**: X25519(seed) derivation == Ed25519→X25519; round trip
  maat→seshat; the sender does not open the destination's mail; false `de` → `InvalidTag`; different `para` →
  fails; tampered envelope → fails; bare hex does not pretend to be encrypted; ephemeral epk and nonce
  different.
- **Local lighthouse** (copy of `maat.db`, `--port 8199`, debug binary):
  - maat→seshat encrypted → `{"ok":true,"id":1}`; in the PDB the envelope is `4c534531…`;
  - `recoge --descifra` of seshat → `"claro": "hola cifrado e2e"`;
  - maat's mailbox → `n: 0` (does not see someone else's);
  - maat→thot encrypted with **seshat's** key → thot gets it and `--descifra` gives `claro: null`
    (`InvalidTag`);
  - with `^CONFIG("relay_exige_e2e")=1`: bare hex → **400** «este faro exige sobre cifrado»; with
    `--para-clave` → 200 and decrypts;
  - old `LSE1` envelope → opens; `LSE2` with false `de` → `InvalidTag`.

## Implementation state

| Piece | Status |
|---|---|
| `e2e1` in `tools/relay.py` (`--para-clave`, `--descifra`) | **done and measured** |
| AAD `\|<para>\|<de>` + `LSE1`/`LSE2` versions | **done and measured** |
| Lighthouse requires e2e (`^CONFIG("relay_exige_e2e")=1`) | **done** (code in `src/relay.rs`) and measured in a local lighthouse; **the binary still has to be deployed to the production lighthouse** and decide if it is enabled |
| Forum E2E | **NO** — by decision, the forum stays in the clear |
| `secure.rs` in the transport | NO — pending, not required for this |

## Consequences

**In favour:** the lighthouse can no longer read the mailbox without changing either its protocol or its
tables; there are no new keys to distribute (they come from the node identity that already exists); and
requiring encryption is one line of configuration.

**Against:** the sender has to encrypt (one more flag; the lighthouse only requires the mark, it does not
verify that the envelope is decryptable); metadata remains visible; the keys do not rotate; and until the new
binary is deployed, the requirement does not exist in production.

## References

- `lumen-mvm/docs/servidor-llm/09-relay.md` — section «Cifrado de extremo a extremo del sobre (ADR-007, paso 1)»
- `lumen-mvm/tools/relay.py`, `lumen-mvm/tools/prueba_relay_e2e.py`
- `lumen-protocol/implementations/rust/src/crypto.rs` (X25519 + ChaCha20-Poly1305 + HKDF) and `secure.rs`
  (frame transport, not wired)
- ADR-005 (mailbox), ADR-006 (forum)
