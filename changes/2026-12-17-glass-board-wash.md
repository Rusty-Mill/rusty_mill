---
category: Added
changelog: The Mill Board tab's glass bars sit over a soft accent wash, so the glass has something to blur (glass L5 follow-up, card #1845).
---
## 2026-12-17 - Accent wash behind the Mill Board glass bars

- **Added:** in `rusty_board_ui`, the glass header and column strip (`view_with` with `Some(flags)`) are drawn over a soft accent wash: twelve opaque strips from the panel colour toward the accent, at most 22% accent, brightest a quarter of the way across. The glass blurs the strip edges into a gradient. The wash was chosen by Nano (D1163) over scrolling cards under the bars or keeping the bars flat. No new colour: it mixes the existing `base` and `accent`.
- **Not changed:** `view`, `scene` and `paint` stay opaque with no wash. Opaque chrome (reduced transparency, increased contrast) gets no wash, since it would hide it. Card rows and content panels are untouched. Text on the bars is still the primary text colour.
- **Tests:** the wash is two strips of colours between the panel and the peak, absent for the plain tab and for opaque chrome; the washed chrome on the CPU is pinned by a fingerprint; the existing "rows below the bars are unchanged" test still passes.
- **Known limits:** the wash is decoration the host switch turns on with the glass (still off); cards scrolling under the bars stays a possible later change. Real-GPU look not checked here.
