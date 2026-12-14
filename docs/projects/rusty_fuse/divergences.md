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
| WF-3 | Names are case-sensitive: `HELLO.TXT` does not find `hello.txt`. The owner's decision (2026-12-13) | NTFS ignores case | `path_errors_match_ntfs` |
| WF-4 | Every refused change is `STATUS_ACCESS_DENIED`, not "write protected": a full-access ACL lets write and delete opens succeed | read-only media | `every_change_is_refused_and_the_backend_is_untouched` |
| WF-5 | `ReadFile` on a directory handle is `STATUS_INVALID_PARAMETER`; the driver answers, not the adapter | NTFS: `STATUS_INVALID_DEVICE_REQUEST` | `path_errors_match_ntfs` |
| WF-6 | A file opened with a trailing backslash (`hello.txt\`) opens; the driver drops the backslash before the adapter sees it | NTFS: `STATUS_NOT_A_DIRECTORY` | `path_errors_match_ntfs` |
| WF-7 | The volume reports total and free size 0: the port has no `statfs` | real capacity | not asserted |
| WF-8 | A name ending in a dot or space, or a bare device name (`CON PRN AUX NUL CONIN$ CONOUT$`, `COM1`-`COM9`, `LPT1`-`LPT9` and the superscript digits, any case), is left out of listings and recorded. Listed, `a.` opened the file `a` and `NUL` the null device. Names with an extension (`nul.txt`, `aux.md`) are served; measured on Windows 11 only | listing every port name | unit test `names_win32_would_read_as_another_name_are_left_out`; `names_that_cannot_be_files_are_left_out_and_recorded` in `tests/vmd.rs` |
| WF-9 | With the `rusty_fuse_vmd` backend, a file held open keeps the content it was opened with, while its reported size follows the store (the port's `getattr` takes no handle). A reader that sizes its buffer from a later query can see a short or cut-off read | NTFS size and content agree on one handle | `an_open_handle_keeps_one_version_while_getattr_moves_on` in `rusty_fuse_vmd/tests/store.rs` (port level, not through the driver) |
| WF-10 | A report that cannot render (no snapshot, bad template) is a file of size 0: it lists and stats, and opening it for data fails with `STATUS_UNEXPECTED_IO_ERROR` (D1099, owner decision 2026-12-14). So the adapter asks the backend to open a file only when the granted access includes read or execute | a file whose size is its content's, and that opens | `documents_and_reports_are_read_and_changes_show_on_the_next_open` in `tests/vmd.rs`; unit test `the_backend_opens_a_file_only_for_data_access` |
