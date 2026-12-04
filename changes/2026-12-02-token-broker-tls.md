---
category: Added
changelog: rusty_token_broker can terminate TLS itself (tls_cert_path, tls_key_path) through rusty_serve's accept wrapper.
---
## 2026-12-02 - rusty_token_broker: in-process TLS

- **Added:** `tls_cert_path` and `tls_key_path` (PEM) in the broker config. Set together they make the listener TLS (`rusty_tls::TlsAcceptor` through `rusty_serve::Server::with_accept_wrapper`), and a non-loopback `listen` is then allowed. The key file must be mode 0600 like an App key; a certificate/key mismatch, an unreadable file or a bad PEM stops the start. Only one of the two paths, or both together with `behind_tls_terminator = true`, is refused. `behind_tls_terminator = true` without TLS stays allowed for an external terminator. Tests make a real TLS request to the binary, trusting a throwaway self-signed certificate.
- **Known limitations:** no client-certificate auth, no certificate reload (restart to change), no expiry warning. The certificate is parsed with the crate's own small PEM reader (workspace `rusty_base64`); no PEM crate exists in the workspace to share. The TLS handshake has a 10 second total deadline (`rusty_serve::Server::with_handshake_timeout`), so a client dripping bytes cannot hold a connection slot. Encrypted private keys are refused with a clear error. The server drops connections without a TLS `close_notify`, so a strict client may report an unexpected EOF.
