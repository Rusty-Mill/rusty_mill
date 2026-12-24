---
category: Added
changelog: Wheelhouse's Let Em Loose tab draws its stages strip and panel headings as chrome glass, on the CPU and GPU, opaque under reduced transparency or high contrast.
---
## 2026-12-24 - Glass chrome on the Let Em Loose tab

- **Added:** the stages strip and the headings of the intent, claims and inbox panels sit on chrome glass over the soft accent wash, as the board's and Portfolio's bars do (D1132, card #1948). The tab keeps its pixmap painter (a full port to a node tree would reverse D1156 C4): each bar is a small scene, wash and glass, drawn by the shared `glass::Raster` (GPU with a CPU fallback), cached for the last eight sizes only (a resize cannot grow it), and copied in under the text (a bar off the pixmap or in a tiny one is skipped). Rows and bodies stay opaque, and text on a bar is `text` or `accent` only (muted and dim text lose their contrast over the wash, `Chrome::glass`). Reduced transparency or increased contrast make the bars opaque with no wash; `WHEELHOUSE_GLASS=0` turns the glass off.
- **Changed:** `LelHost::new` takes the glass flags, as the other glass tabs do.
- **Known limitations:** no Beast (GPU) capture yet; the card's capture step needs that machine. The waiting-on-you tab keeps its plain headings.
