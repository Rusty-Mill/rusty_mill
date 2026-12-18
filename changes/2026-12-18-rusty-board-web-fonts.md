---
category: Changed
changelog: The Mill Board browser page fetches its interface font beside the wasm instead of embedding it, taking the CPU module from 172 KB to 103 KB gzipped.
---

## 2026-12-18 - rusty_board_web: fonts beside the wasm (card #1834)

`UiText::from_bytes` builds the interface text from font files, so a host that does not call `UiText::embedded` drops the embedded copies at link time. `rusty_board_web` and `rusty_board_web_gpu` now take the two Instrument Sans files from the page, which fetches them once (the browser caches them) and shares them between the rungs: the CPU module goes from 379 KB / 172 KB gzipped to 251 KB / 103 KB, under the 150 KB first-load budget (D1141), and the WebGPU module from 231 KB to 158 KB gzipped. `brd_new` now takes the two fonts (pointer and length each) and `Host::new` and `Board::create` take their bytes; every other `rusty_render` caller is unchanged. The CI artifact carries the fonts with the page; whatever serves the page must serve `InstrumentSans-Regular.ttf` and `InstrumentSans-Medium.ttf` next to it (and their `OFL.txt`).
