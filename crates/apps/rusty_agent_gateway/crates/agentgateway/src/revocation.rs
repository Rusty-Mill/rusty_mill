//! Keeps a route's revoked-token list current (`lelPolicy.revoked`, Let Em
//! Loose #1382 slice 3, D249, D250).
//!
//! One thread per route that has a list. Every [`POLL`] it re-reads the file
//! if it changed and ends the MCP sessions of every token now revoked. It
//! polls rather than watching the file: a watcher would be a new dependency
//! for a file that changes a few times an hour. The thread holds the list and
//! the handler weakly and ends once the gateway that owns them is dropped.

use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentgateway_auth::RevokedList;
use rusty_mcp_server::HttpHandler;

/// How often the list is looked at: how late, at most, a revocation takes
/// effect.
pub(crate) const POLL: Duration = Duration::from_secs(1);

/// Load `lelPolicy.revoked`, if the route names one. A list that can't be
/// read stops startup.
pub(crate) fn load(
    policy: Option<&agentgateway_config::LelPolicy>,
    at: &str,
) -> anyhow::Result<Option<Arc<RevokedList>>> {
    let Some(path) = policy.and_then(|p| p.revoked.as_deref()) else {
        return Ok(None);
    };
    let list = RevokedList::load(path)
        .map_err(|e| anyhow::anyhow!("{at}.policies.lelPolicy.revoked: {e}"))?;
    Ok(Some(Arc::new(list)))
}

/// Start the thread that keeps `list` current and ends revoked tokens'
/// sessions on `handler`, when the route serves MCP.
///
/// # Errors
/// The thread could not be started.
pub(crate) fn watch(
    list: &Arc<RevokedList>,
    handler: Option<&Arc<HttpHandler>>,
    at: &str,
) -> anyhow::Result<()> {
    let list = Arc::downgrade(list);
    let handler = handler.map(Arc::downgrade);
    let name = at.to_owned();
    std::thread::Builder::new()
        .name("lel-revoked".to_owned())
        .spawn(move || {
            loop {
                std::thread::sleep(POLL);
                if !tick(&list, handler.as_ref(), &name) {
                    return;
                }
            }
        })
        .map(drop)
        .map_err(|e| anyhow::anyhow!("{at}.policies.lelPolicy.revoked: starting its watcher: {e}"))
}

/// One look at the list; `false` once the gateway is gone.
fn tick(list: &Weak<RevokedList>, handler: Option<&Weak<HttpHandler>>, at: &str) -> bool {
    let Some(list) = list.upgrade() else {
        return false;
    };
    let handler = handler.and_then(Weak::upgrade);
    for (jti, claims) in list.reload(now()) {
        let ended = handler.as_ref().map_or(0, |h| h.end_sessions_of(&claims));
        rusty_log::info!(route = %at, %jti, ended, "revoked token; its sessions ended");
    }
    true
}

/// Unix seconds. A clock before 1970 reads as 0, which forgets no token
/// early.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
