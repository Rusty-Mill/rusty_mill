//! A stub HTTP server for tests that need a peer which is not this crate's
//! own server: a webhook receiver, or another SDK's agent.

use std::net::SocketAddr;

/// Serves `router` on a loopback port, on a runtime of its own on a thread
/// of its own, for the rest of the test process. Returns its address.
pub fn serve(router: rusty_axum::Router) -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let addr = listener.local_addr().expect("local address");
    std::thread::spawn(move || {
        let runtime = rusty_tokio::Runtime::new().expect("stub server runtime");
        runtime.block_on(async move {
            let listener = rusty_tokio::io::TcpListener::from_std(listener).expect("register the listener");
            let _server = rusty_axum::serve(listener, None, rusty_axum::ServeOptions::default(), router)
                .expect("start the stub server");
            std::future::pending::<()>().await;
        });
    });
    addr
}
