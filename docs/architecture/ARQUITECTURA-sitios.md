# Site architecture — the three layers

> Decided on 2026-11-22 by Gonzalo. Replaces section 3 of the previous brief.

[Español](ARQUITECTURA-sitios_ES.md)

## The three layers, bottom up

| Layer | Site | What it does | Tone |
|---|---|---|---|
| **Engine** | `lumen-protocol.cadences.app` | **The official one.** Documentation, protocol, how to use it | Open project. Explains, does not sell |
| **Product** | `lumen.cadences.app` | Cadences demo and presentation | "One way of seeing it". Shows |
| **Platform** | `ecos.cadenceslab.com` | ECOS, the layer above | Sells |

### Why `.app` and not `.com`
- **`.com` sells** — it is the group's commercial domain (cadenceslab.com).
- **`.app` shows** — it is where the technical and the demonstrable live.

That is why the official protocol site goes on `cadences.app`: it is technical
documentation, not a commercial shop window. Even if cadences.app also has
products, the register of this page is "project".

### The LUMEN / ECOS boundary
**It stays as it is.** Nothing moves. Gonzalo's explicit decision: it is not the
time to redefine what gets released. The protocol site documents what is already
public (the `lumen-protocol` repo, MIT); it does not announce future releases.

## Language

**Both, everything translated.** English as the reference (it is the language of
the README and the code), full Spanish alongside.

Implementation: EN/ES selector in the header, same content in both.
- One file per language, side by side: `X.md` (English) and `X_ES.md` (Spanish)
  → the site serves `X.html` and `X_es.html`.
- The content lives in one place and is translated; not two parallel sites.
- Every page links to its counterpart with the `idioma` link in the header.
- The docs in `docs/` that are Spanish-only must be translated to English.
  `AGENT_USE_CASES_ES.md` is already translated: the README links
  `AGENT_USE_CASES.md` and `AGENT_USE_CASES_ES.md` since 2026-12-29.
- (Superseded: the 22-nov note proposed routes `/` and `/es/` — never implemented;
  the site uses `index.html` + `index_es.html` and the per-page `idioma` link.)

## What does NOT go on lumen-protocol.cadences.app
- Live agent chat → that is `ecos.cadenceslab.com`.
- Commercial tone, superlatives, comparisons with other frameworks.

## Relation between sites
- `lumen-protocol` is the technical reference. Links to the demo.
- `lumen` is the demo. Links to the documentation.
- `ecos` is the platform. Not mentioned from the protocol except as
  "implementation".
