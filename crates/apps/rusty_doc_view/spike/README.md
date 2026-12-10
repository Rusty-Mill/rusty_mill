# rusty_doc_view Phase 0 spike (card #1591)

**Throwaway.** A bare Tauri 2 window on one Claude Doc link. It answers: can we
sign in inside an embedded webview, does the doc render, does the session
survive a restart. Design: the "Desktop viewer for Claude Docs" Claude Doc.
Not compiled in cloud CI or by the cloud session that wrote it (no WebView2
there): the first build on Windows is part of the test; fix any compile slip
and note it in the findings.

## Run (Windows 10/11, about 15 minutes)

Needs Rust (the pinned toolchain installs itself via `rust-toolchain.toml`) and
the Visual Studio C++ build tools. WebView2 ships with Windows 11 and current
Windows 10.

```powershell
cd crates\apps\rusty_doc_view\spike
cargo run -- "https://claude.ai/artifact/<id-of-a-doc-you-can-open>" 2> spike.log
```

Use a doc you own. Do **not** change the user agent or inject anything: that is
a non-goal and would invalidate the test.

## Steps and what to record

Copy `FINDINGS.md`, fill it in, and paste it as a comment on card #1591.

1. **Sign-in, email route.** In the window, sign in with the emailed link or
   code. Record: completes / refused / loops (bot check?).
2. **Sign-in, Google route.** Try "Continue with Google". Expected to be
   refused (Google blocks embedded webviews). Record the exact message.
   If both routes fail: stop; the live-source decision gets revisited
   (fallback `DocRef::Local`). Do not try workarounds.
3. **Render.** Does the doc open with its diagrams and widgets? Screenshot.
4. **Chrome.** What does `/artifact/<id>` show around the doc on its own:
   sidebar, chat panel, header, nothing? Screenshot.
5. **UUID question.** Close the app. Take a chat link
   `https://claude.ai/chat/<chat-uuid>?artifact=<uuid>` for the same doc,
   run again with the UUID form `https://claude.ai/artifact/<uuid>`. Does it
   load directly or redirect to the short id? The log is redacted (scheme,
   host and `/artifact/...` category only; no ids, query or fragment), so it
   is safe to paste but cannot show the id form. Note by eye whether the page
   loads and how many `[nav]` lines the run logs.
6. **Restart.** Close the window, run again. Still signed in? (Cookies live in
   `%LOCALAPPDATA%\dev.rustymill.docviewspike\EBWebView`.)
7. **Off-site links.** Click a link to another site. The spike lets it load
   in the window (the real app sends it to the system browser): just note it.

After recording, delete that profile folder if you do not want the session kept.
