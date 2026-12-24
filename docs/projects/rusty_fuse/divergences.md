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
| WF-7 | A read-only volume reports total and free size 0, a writable one a made-up 1 GiB of each: the port has no `statfs`, and with no free space Windows programs refuse to save | real capacity | not asserted |
| WF-8 | A name ending in a dot or space, or a bare device name (`CON PRN AUX NUL CONIN$ CONOUT$`, `COM1`-`COM9`, `LPT1`-`LPT9` and the superscript digits, any case), is left out of listings and recorded. Listed, `a.` opened the file `a` and `NUL` the null device. Names with an extension (`nul.txt`, `aux.md`) are served; measured on Windows 11 only | listing every port name | unit test `names_win32_would_read_as_another_name_are_left_out`; `names_that_cannot_be_files_are_left_out_and_recorded` in `tests/vmd.rs` |
| WF-9 | With the `rusty_fuse_vmd` backend, a file held open keeps the content it was opened with, while its reported size follows the store (the port's `getattr` takes no handle). A reader that sizes its buffer from a later query can see a short or cut-off read | NTFS size and content agree on one handle | `an_open_handle_keeps_one_version_while_getattr_moves_on` in `rusty_fuse_vmd/tests/store.rs` (port level, not through the driver) |
| WF-10 | A report that cannot render (no snapshot, bad template) is a file of size 0: it lists and stats, and opening it for data fails with `STATUS_UNEXPECTED_IO_ERROR` (D1099, owner decision 2026-12-14). So the adapter asks the backend to open a file only when the granted access includes read or execute | a file whose size is its content's, and that opens | `documents_and_reports_are_read_and_changes_show_on_the_next_open` in `tests/vmd.rs`; unit test `the_backend_opens_a_file_only_for_data_access` |

## WinFsp, writable (`mount_rw` over `rusty_fuse_vmd`)

WF-1 to WF-10 apply, except WF-4: here the ACL itself refuses what a node does not allow.
Tests are in `rusty_fuse_winfsp/tests/write.rs`.

| # | Behaviour | Instead of | Asserted by |
|---|---|---|---|
| WF-11 | A save the store refuses when the file is closed still looks successful to the program: `Cleanup` returns nothing. The content becomes a conflict copy or a recovery file (D1109). A program that flushes first is told (sharing violation for a conflict) | a failed save the program sees | `a_stale_save_becomes_a_conflict_copy_in_the_drive`, `content_the_store_cannot_hold_goes_to_the_recovery_folder` |
| WF-12 | Setting times, attributes or security succeeds and changes nothing: the store keeps none, and `ReplaceFileW` copies the ACL as it saves | NTFS keeps them | `new_files_are_stored_and_reports_stay_read_only` (times) |
| WF-13 | Only the user running the mount may write; everyone may read. Report files are read-only, one by one | an inherited ACL | `new_files_are_stored_and_reports_stay_read_only` |
| WF-14 | A file whose new name is an editor scratch name (`~$*`, `.~*`, `*.tmp`, `*~`, `.*.swp`, `4913`) is held in memory and never stored; what is left at unmount goes to the recovery folder | every file is kept | `scratch_files_stay_out_of_the_store` |
| WF-15 | Only UTF-8 text is stored, up to 64 MiB a file | any bytes | `content_the_store_cannot_hold_goes_to_the_recovery_folder` |
| WF-16 | A deleted document keeps its history, and a new file of the name continues it (D1110) | the file is gone, or in the Recycle Bin | `delete_rename_and_folders` |
| WF-17 | A folder with no document in it lasts only until unmount | folders persist | `delete_rename_and_folders` (kept while mounted) |
| WF-18 | A temporary file renamed over a document saves it, and is refused with a sharing violation if the document changed since the temporary file was made | the rename replaces whatever is there | `a_temporary_file_renamed_over_a_document_saves_it`, `replace_file_w_saves_the_document` |
| WF-19 | A document renamed to a scratch name is only hidden: unmounting, or deleting the scratch name, brings it back | the rename persists | `a_backup_rename_save_keeps_one_history`; `a_backup_renamed_back_or_removed_brings_the_document_back` in `rusty_fuse_vmd/tests/namespace.rs` |
| WF-20 | An emptied file waits up to two seconds for a write to follow before the empty state is stored, so truncate-close-write saves are one revision, and a read from the store alone sees the old content meanwhile | the truncation is visible at once | `emptying_a_file_and_writing_it_in_a_second_open_is_one_revision`, `powershell_saves_and_appends` |
| WF-21 | A write that would take a file past 64 MiB fails and the file is refused whole: the stored file stays as it was and what fitted is in the recovery folder | a full-size file | `a_file_over_the_size_cap_is_refused_whole` |

## Linux FUSE (`rusty_fuse_linux`) and Windows adapters: operations not offered (card #1945)

Windows adapters (WinFsp, ProjFS) have no equivalent call in the port: extended attributes,
exchange rename and preallocation are not offered there. Extended attributes are the optional
`Xattrs` capability (owner, 2026-12-24: build it, card #1945 is its consumer); `RENAME_EXCHANGE` and
`fallocate` stay unsupported (the expert's ruling: exchange needs a `Writable` change in its own card).

| # | Behaviour | Instead of | Asserted by |
|---|---|---|---|
| LX-1 | `SETXATTR`, `GETXATTR`, `LISTXATTR`, `REMOVEXATTR` are served only through `mount_rw_xattrs` (a backend implementing `Xattrs`); on `mount_ro` and `mount_rw` they answer `ENOSYS`, so the kernel returns `ENOTSUP` to the caller | extended attributes on every mount | `xattr_without_a_backend_and_fallocate_answer_enosys`, `xattr_round_trip_through_the_wire` |
| LX-2 | `renameat2(RENAME_EXCHANGE)` that reaches a writable session is answered `EINVAL`; a read-only mount (`MS_RDONLY`) fails it `EROFS` in the kernel first | an atomic swap | `rename_exchange_is_refused` |
| LX-3 | `FALLOCATE` answers `ENOSYS`; the kernel returns `EOPNOTSUPP` to `fallocate(2)` | preallocation | `xattr_without_a_backend_and_fallocate_answer_enosys` |
| LX-4 | Attribute values are limited by the backend (`MemFs`: 64 KiB, `FileTooLarge`); a `getxattr`/`listxattr` buffer too small is `ERANGE`. `FUSE_SETXATTR_EXT` is not negotiated, so `setxattr` flags other than create, replace or none (unknown bits too) are `EINVAL`, and a name with an embedded NUL is refused by the backend. Not asserted through a real mount (needs root and `/dev/fuse`) | any size the kernel allows | `xattr_round_trip_through_the_wire` |
