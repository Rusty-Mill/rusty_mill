---
category: Added
changelog: rusty_whisper's whisper-talk-llama no longer answers its own voice, prints per-turn stage timing, can transcribe on a remote server, and ships a Windows speak script (experiment).
---
## 2026-12-31 - whisper-talk-llama: Windows voice loop experiment

- **Fixed:** audio recorded while a reply is spoken is dropped, so the bot does not answer its own voice.
- **Added:** one `[timing] stt=… llm=… speak=…` line per turn on stderr, to show which stage makes a conversation slow.
- **Added:** `examples/talk/speak.ps1`, a `--speak` command for Windows' built-in voices, and README steps for running the loop against `rusty_provider`.
- **Added:** `--stt-host`/`--stt-port`/`--stt-path` send each utterance to an OpenAI-compatible transcription server (`src/stt_client.rs`), so a larger Whisper model can run on a GPU elsewhere.
- **Known limitations:** experiment only. Checked by unit tests on Linux; not yet run on Windows with a microphone. Replies are not streamed and cannot be interrupted.
