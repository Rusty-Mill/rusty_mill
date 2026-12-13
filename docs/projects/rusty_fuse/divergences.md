# rusty_fuse divergence registry

Where a mount behaves differently from the port or from the OS's own filesystem
(`design.md` § Testing). Numbered per adapter, never renumbered. Each entry names the test
that asserts it.

## WinFsp, read-only (`rusty_fuse_winfsp`)

Measured on WinFsp 2.2.26323; tests are in `rusty_fuse_winfsp/tests/mount.rs`.

| # | Behaviour | Instead of | Asserted by |
|---|---|---|---|
| WF-1 | A symlink is left out of listings and opening it is "not found"; the adapter records it (`Mount::skipped`) | the port's `Symlink` node | `a_symlink_is_not_shown` |
| WF-2 | A name Windows cannot spell (`\ / : * ? " < > \|`, control characters, not WTF-8) is left out of listings and recorded | listing every port name | unit test `symlinks_and_names_windows_cannot_spell_are_left_out` |
| WF-3 | Names are case-sensitive: `HELLO.TXT` does not find `hello.txt`. Open question for the owner, not yet decided | NTFS ignores case | `path_errors_match_ntfs` |
| WF-4 | Every refused change is `STATUS_ACCESS_DENIED`, not "write protected": a full-access ACL lets write and delete opens succeed | read-only media | `every_change_is_refused_and_the_backend_is_untouched` |
| WF-5 | `ReadFile` on a directory handle is `STATUS_INVALID_PARAMETER`; the driver answers, not the adapter | NTFS: `STATUS_INVALID_DEVICE_REQUEST` | `path_errors_match_ntfs` |
| WF-6 | A file opened with a trailing backslash (`hello.txt\`) opens; the driver drops the backslash before the adapter sees it | NTFS: `STATUS_NOT_A_DIRECTORY` | `path_errors_match_ntfs` |
| WF-7 | The volume reports total and free size 0: the port has no `statfs` | real capacity | not asserted |
