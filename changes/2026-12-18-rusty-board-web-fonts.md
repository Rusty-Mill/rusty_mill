---
category: Changed
changelog: The Mill Board browser page fetches its interface font beside the wasm instead of embedding it, taking the CPU module from 172 KB to 103 KB gzipped (the fonts add about 73 KB on a cold first load).
---

## 2026-12-18 - rusty_board_web: fonts beside the wasm (card #1834)

`UiText::from_bytes` builds the interface text from font files, so a host that does not call `UiText::embedded` drops the embedded copies at link time. `rusty_board_web` and `rusty_board_web_gpu` now take the two Instrument Sans files from the page, which fetches them once (the browser caches them) and shares them between the rungs: the CPU module goes from 379 KB / 172 KB gzipped to 251 KB / 103 KB, under the 150 KB wasm budget (D1141), and the WebGPU module from 231 KB to 158 KB gzipped. That is the module alone: a cold first load also fetches the two fonts (about 73 KB gzipped, cached afterwards and shared by both rungs), so about 176 KB for the CPU rung and 231 KB for the WebGPU rung before the page's HTML and JavaScript; CI prints both figures. `brd_new` now takes the two fonts (pointer and length each) and `Host::new` and `Board::create` take their bytes; every other `rusty_render` caller is unchanged. The CI artifact is one folder holding the page, both wasm modules and the fonts, checked by `tests/package_check.mjs`; whatever serves the page must serve `InstrumentSans-Regular.ttf` and `InstrumentSans-Medium.ttf` next to it (and their `OFL.txt`).

The page's failure dialog keeps the keyboard focus (startup no longer moves it to the canvas), and the board's keys, Tab and Enter included, are taken only while a renderer is live and focus is on the page itself, so Reload can be reached and activated from the keyboard. `tests/failure_dialog.mjs` checks this in Chromium with a rejected font; it runs in CI with the Playwright install the mux web checks already use.
