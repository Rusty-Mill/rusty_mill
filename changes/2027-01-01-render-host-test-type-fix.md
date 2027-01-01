---
category: Fixed
changelog: A rusty_render_host test no longer fails Windows clippy with a type-inference error.
---
## 2027-01-01 - rusty_render_host test compiles under Windows clippy

- **Fixed:** `a_used_key_is_not_also_routed_and_an_unused_one_is` compared the routed list to an untyped `[]`, which Windows clippy rejects (E0282). It now asserts `is_empty()`.
