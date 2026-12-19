---
category: Security
changelog: rleval-app sign-in now has regression tests for refusing a non-https redirect URI and a refused login answering 403 with no session cookie.
---
## 2026-12-19 - rleval-app: sign-in refusal regression tests

- **Security:** tests pin that `Oidc::new` refuses an http, lookalike-loopback or non-http redirect URI without leaking the client secret, and that a refused callback is a 403 with no `Set-Cookie`. Both already held on main; no behaviour changed.
- **Known limitations:** the allow-list refusal itself (`unlisted_email`: error, no session) was already covered in `oidc.rs`; the callback test uses a stub provider, so it pins the HTTP mapping only.
