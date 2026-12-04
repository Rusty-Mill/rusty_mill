---
category: Added
changelog: rusty_serve gained Server::with_accept_wrapper, a hook to wrap each accepted connection (for TLS) before HTTP is parsed.
---
## 2026-12-02 - rusty_serve: accept wrapper for TLS

- **Added:** `Server::with_accept_wrapper`, the `Conn` trait (`Read + Write + Send`) and the `AcceptWrapper` type. A wrapper turns each accepted `TcpStream` into a `Box<dyn Conn>` on the connection's own thread, after the idle timeout is set on the socket, so a stalled handshake is bounded by `Limits::idle_timeout`. A wrapper that fails or panics closes the connection and frees its `max_connections` slot (the slot is now released by a drop guard, so a panic in a handler no longer leaks it either). `serve_connection` and the response writers are generic over the transport. `rusty_serve` still has no TLS dependency.
- **Known limitations:** a connection refused for being over `max_connections` is answered with a plain `503` on the raw socket and is never wrapped, so a TLS client sees a failed handshake. With no wrapper set, behaviour is unchanged.
