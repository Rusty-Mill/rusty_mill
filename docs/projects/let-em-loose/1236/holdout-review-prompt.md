You review a holdout test suite before it is frozen. Builders will build an
app from the intent below and will never see these tests. They see only which
file passed or failed. Your job is to find places where a test tells them how
to build, or checks something the intent does not promise.

# The intent

{intent}

# The suite

{files}

# Categories

- `internal-structure`: the test depends on how the app stores or organises
  data internally (the `--state` contents, module names, database layout).
- `prescribes-method`: the test only passes for one way of finding duplicates
  (a named hash, a block size, a scan order).
- `beyond-contract`: the test checks something that neither the intent nor its
  `command_line` lines state (exact wording, ordering, extra JSON fields).
- `one-design`: the test would fail for a reasonable design that keeps every
  promise in the intent.
- `other-hint`: any other implementation hint.

# Output format

One line per finding, `FLAG <file> <category>`, using only the file names and
categories above. If you find nothing, reply with the single line `CLEAN`.
Reply with nothing else.
