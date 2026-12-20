---
category: Added
changelog: "rusty_term: hosted tabs can now receive the pointer (move, press, release, wheel) through a new ExternalTab::pointer hook; the default ignores it (card #1863, D1209)."
---
## 2026-12-20 - rusty_term: pointer input for hosted tabs

- **Added:** `gui::TabPointer` (`Move`, `Press`, `Release`, `Wheel`, in the page's own px) and `ExternalTab::pointer(&mut self, TabPointer, &Poster)`, a default no-op, so every existing tab compiles and behaves as before. A neutral type, so rusty_term gains no dependency on the UI host.
- **Changed:** while a hosted tab's page is shown (and no popover, confirm, overview or settings page covers it, and the pointer is not over the explorer panel), the window forwards the pointer moving over the page, a left press on it and a left release, and the wheel, then repaints. The window's own handling of a press (resize edge, chrome) runs as before; the wheel, which the window used to drop over a tab page, now goes to the tab only.
- **Why:** Board and Portfolio tabs only received keys, so they could not adopt `Frame::route` (D1171). This is the prerequisite PR Nano approved (D1209, as D1130 required).
- **Known limitations:** No tab uses the hook yet; Board and Portfolio adoption is the next PR. The coordinate maths and wheel sign are unit-tested; the forwarding itself needs a real window to exercise. Wasm size delta not measured (not a wasm crate).
