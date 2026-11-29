# rusty_compress

[![CI](https://github.com/baileyrd/rusty_compress/actions/workflows/ci.yml/badge.svg)](https://github.com/baileyrd/rusty_compress/actions/workflows/ci.yml)

A sans-IO stream compression and decompression crate. `decompress_deflate`
reads every RFC 1951 block type (stored, fixed and dynamic Huffman), with a
`decompress_deflate_limited` form that stops at an output cap for untrusted
input. `compress_deflate` still emits only stored blocks, and
`CompressionLevel` has no effect. Gzip and Zlib framing is not implemented
here.

`rusty_compress` provides clean, safe `compress_deflate` and `decompress_deflate` primitives.

## License

Licensed under either of [Apache License, Version 2.0](./LICENSE-APACHE) or [MIT license](./LICENSE-MIT) at your option.
