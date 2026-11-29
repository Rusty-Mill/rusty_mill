You write a holdout test suite for an app that other people will build. You
see only the app's intent, below. The builders never see your tests; they see
only which test file passed or failed. Write tests that check what the intent
promises, and nothing about how the builders choose to build it.

# The intent

{intent}

# What to write

Exactly four files, one per profile. Each file is one Python 3 script.

| File | Profile | Covers these intent lines |
|---|---|---|
| match.py | holdout:match | always 3 (the byte-identical kind), never 4, examples 1, 2 and 4 |
| image.py | holdout:image | always 3 (the same-image kind), always 4, example 3 |
| safety.py | holdout:safety | always 1 and 2, never 1, 2 and 3, reversibility |
| resume.py | holdout:resume | targets crash_loss and incremental_rescan (behaviour only, not speed) |

# Rules

1. Python 3 standard library only. No third-party imports.
2. The working directory is the root of the builders' repository. Reach the
   app only by running `seam/run` as the `command_line` lines describe, through
   `subprocess` with a timeout. Parse its JSON from stdout.
3. Build every fixture at run time inside a fresh `tempfile` directory, from a
   fixed seed, so every run sees the same bytes. Build image files in the
   script with the standard library. No single fixture file over 8 MiB, and
   under 64 MiB in total per script.
4. Check only what the intent and the `command_line` lines state. Treat group
   ids as opaque. Don't depend on group or file order, on the exact
   `keeper_reason` wording, on what `seam/run` keeps in its `--state`
   directory, or on how the app finds duplicates.
5. Windows-only lines (drive letters, mapped drives, UNC paths, the GUI, the
   web UI) are tested elsewhere. Where the intent speaks of a NAS share or a
   second drive, use a second scan root.
6. No network. No sleeps, except where a test must wait to interrupt a scan.
7. Print one line per check, `PASS <name>` or `FAIL <name>: <reason>`. Exit 1
   if any check failed, 0 otherwise. A crash or timeout in `seam/run` is a
   failed check, not a crash of the script.
8. Each script runs on its own, in under 10 minutes, including the first call
   to `seam/run`, which may build the app.

# Output format

Reply with the four files and nothing else, each in this exact form:

=== FILE: match.py ===
<the whole file>
=== END FILE ===

{feedback}
