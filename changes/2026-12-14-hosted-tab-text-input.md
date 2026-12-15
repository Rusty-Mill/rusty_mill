---
category: Added
changelog: Hosted GUI tabs can take typed text (`ExternalTab::captures_text` and `text`, `TabKey::Backspace` and `Escape`).
---
## 2026-12-14 - Hosted tabs can take typed text

- **Added:** `ExternalTab::captures_text()` (default false) and `ExternalTab::text(&str, &Poster)`, plus `TabKey::Backspace` and `TabKey::Escape`. While a tab captures text, the window gives it printable keys (the command letters A, R and P included), IME commits, Backspace, Esc and Enter; arrows still work. Prerequisite for the Wheelhouse comment box (card #1810, D1130).
- **Known limitations:** no paste path yet, and no caret or field drawing; the tab paints its own. Tabs that do not override `captures_text` behave as before (Esc does nothing, D105).
