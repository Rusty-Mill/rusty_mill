# macOS FSKit spike: go/no-go (card #1945)

**Verdict: conditional GO for a hands-on spike; NO-GO for any build commitment.** Desk research only,
written without macOS hardware. **Needs manual verification on a Mac** before anything here is
treated as fact. macOS stays low priority (D4, design.md Phase 5).

## What the design already assumes (design.md § macOS)
A small Swift `FSUnaryFileSystem` extension forwards each volume operation over a Unix socket to a
Rust bridge (`rusty_fuse_fskit`); FSKit items map to `NodeId`, `reclaimItem` to `forget`; no caller
pid in the core. No third-party crate on the default build (D7, D8).

## Open unknowns (the spike must answer each on a Mac)
| Unknown | Why it blocks | How to check |
|---|---|---|
| Minimum macOS version. FSKit user-space filesystems arrived in macOS 15.4; the module-based API is newer. Unverified which the target needs | sets the supported-OS floor | build a hello extension on 15.4 and on the newest release |
| Resource type with no block device | the first backend (a document store) has no disk | try `FSGenericURLResource`, and a path-less resource, in the hello extension |
| How the sandboxed extension reaches a socket | the bridge design depends on it | try a socket in an app-group container; check sandbox denial logs |
| Signing entitlement | may be unobtainable for a non-App-Store build, which makes macOS developer-only | a team ID, then enable the extension under System Settings |
| Per-op latency of the socket hop | read-heavy workloads | time `getattr` and `read` through the bridge |
| CI | Apple runners may not enable extensions; mount tests may stay manual | try a GitHub macOS runner |

## Go / no-go rule
GO to build `rusty_fuse_fskit` only if: (1) a block-device-less volume mounts; (2) the extension
reaches the bridge under the sandbox; (3) a developer signing identity can enable it. Any one failing
is NO-GO, and macOS stays "mirror a folder" like the Windows default (D22). This card commits to none
of it.

## Not done here
No Swift, no bridge code, no mount. Nothing in this file was run.
