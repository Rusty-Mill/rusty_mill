---
category: Added
changelog: rusty_render italic and monospace faces; rusty_ui blocks use them (card #2001).
---

## 2026-12-26 - rusty_render italic and mono faces (card #2001)

Refs card #2001. `Weight::Italic` (Instrument Sans Italic) and `Weight::Mono`
(JetBrains Mono, subset), `UiText::from_faces`; `from_bytes` keeps two files
and draws italic and mono in the regular face. `rusty_ui` blocks use the real
faces in place of the muted-colour italic stand-in; code keeps its chip.
Adds 107,408 bytes of embedded fonts (OFL, README updated). The browser host
adopts `from_faces` with its first italic or code use (D1277, D1278).
