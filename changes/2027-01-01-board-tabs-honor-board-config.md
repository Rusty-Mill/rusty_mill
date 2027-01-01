---
category: Fixed
changelog: The Wheelhouse board tabs now read `[board] url` and `client`, falling back to `[lel]`.
---
## 2027-01-01 - Board tabs honor the [board] config

- **Fixed:** `Board::from_config` read only `[lel] board_url`/`board_client`, so `[board] url`/`client` (D1055) did nothing and the tabs said no board was set. It reads `[board]` first and falls back to `[lel]`; a saved `[lel]` config keeps working. The "no board" note now names `[board] url` (card #2012).
