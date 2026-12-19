# rb_rlbot_match

RLBot v5 `match.toml` and `bot.toml` as validated types (RLBOT-PORT.md build step 4, first half).

- **API:** `parse_match` / `parse_bot` (text and base folder in, typed config out; pure) and `load_match` /
  `load_bot` (the only I/O). Relative paths resolve against the file's folder; `root_dir` defaults to it.
- **Illegal states:** `Team`, `CarKind` (a bot car always has its `config_file`; human and Psyonix never do),
  enums for launcher, game mode, existing-match behaviour, skill; `MatchConfig::cars()` is never empty.
- **TOML:** a small in-house reader, no dependency (RLBOT-PORT.md open question 3, sovereignty policy). It
  reads tables, arrays of tables, bare keys, strings, numbers, booleans and single-line arrays; anything else
  is a `Syntax` error with a line number.
- **Not modelled:** `script.toml` and `loadout.toml` contents; mutators stay as the strings written, since no
  consumer needs them typed yet. Unknown keys are ignored; wrong types and unknown enum values are errors.
- **Checked against:** the repo's own `bot.toml` files (`rb_chaser_bot`, `rb_tape_bot`) and hand-written match
  fixtures. The RLBot example files were not copied (licence not checked).
