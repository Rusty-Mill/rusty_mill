---
category: Added
changelog: rusty_compress can now read real DEFLATE (fixed and dynamic Huffman), so rusty_git reads loose objects written by real git. It adds decompress_deflate_limited and an Error::OutputLimit variant.
---
## 2026-11-28 - rusty_compress inflates real DEFLATE (#1573 slice 1)

- **Added:** `decompress_deflate` now reads stored, fixed-Huffman and dynamic-Huffman blocks (it only read stored blocks before). `decompress_deflate_limited(data, max_out)` stops at an output cap, for untrusted input. `rusty_git::zlib::decompress` therefore reads loose objects real git wrote; a new interop test hashes a repetitive file with real `git` and reads the object back.
- **Changed (public API, foundation crate):** `Error` gains the variant `OutputLimit`. An input that was `CorruptData` only for being a compressed block type is now decoded, or `TruncatedInput` if it ends early; a reserved block type (BTYPE 3) is still `CorruptData`.
- **Known limitations:** `compress_deflate` still writes stored blocks only; no gzip or zlib framing in this crate. Packfiles, alternates and index v3/v4 are the next slice (D382).
