# rusty_fuse_linux

The Linux adapter of [rusty_fuse](../rusty_fuse): serves any `Filesystem` to the kernel over raw
`/dev/fuse`. No libfuse, no external crate.

```rust,ignore
let mount = rusty_fuse_linux::mount_ro(fs, Path::new("/mnt/notes"), Fusermount3)?;
// ... use /mnt/notes ...
mount.unmount()?;
```

- **Mounters.** `Fusermount3` (the setuid helper; an ordinary user) is the default. `DirectMount`
  calls `mount(2)` itself and needs root. The `fusermount3` path is not run by the tests, which
  run where the helper is absent.
- **Read-only or writable.** `mount_ro` mounts `MS_RDONLY`; `mount_rw` takes a `Writable` backend
  (create, write, truncate, flush, delete, rename, folders). Saves, conflict copies and recovery
  follow [writable-mount.md](../../../../../../docs/projects/rusty_fuse/writable-mount.md).
- **Try it on a store.** `cargo run -p rusty_fuse_linux --example mount_vmd -- documents.db /mnt/notes [--direct] [--write [--recovery <folder>]]`.
- **Tests.** `sudo cargo test -p rusty_fuse_linux`: the mount tests print `SKIPPED` without root
  and `/dev/fuse`.

Behaviour and the opcode set are in the crate docs (`src/lib.rs`).
