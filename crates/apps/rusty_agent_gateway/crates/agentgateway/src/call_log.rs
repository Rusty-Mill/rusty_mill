//! Opens a route's `lelPolicy.callLog` (Let Em Loose #1382 slice 5,
//! D~lel:1382:s5-call-log-wiring).
//!
//! `agentgateway-mcp` checks the directory and writes the files. This adds
//! the checks that need every route: no two routes share a directory, and
//! none sits inside the route's own policy `dir` or `factory`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agentgateway_mcp::CallLogs;

/// Open `lelPolicy.callLog`, if the route names one. Anything wrong stops
/// startup.
///
/// `seen` holds the directories earlier routes opened.
pub(crate) fn open(
    policy: Option<&agentgateway_config::LelPolicy>,
    at: &str,
    seen: &mut HashSet<PathBuf>,
) -> anyhow::Result<Option<Arc<CallLogs>>> {
    let Some(policy) = policy else {
        return Ok(None);
    };
    let Some(dir) = policy.call_log.as_deref() else {
        return Ok(None);
    };
    let at = format!("{at}.policies.lelPolicy.callLog");
    let logs = CallLogs::open(Path::new(dir)).map_err(|e| anyhow::anyhow!("{at}: {e}"))?;
    let real = std::fs::canonicalize(dir).map_err(|e| anyhow::anyhow!("{at}: {e}"))?;
    let inside =
        |other: &str| std::fs::canonicalize(other).is_ok_and(|other| real.starts_with(other));
    if inside(&policy.dir) || policy.factory.as_deref().is_some_and(inside) {
        anyhow::bail!("{at}: `{dir}` is inside the policy `dir` or `factory`");
    }
    if !seen.insert(real) {
        anyhow::bail!("{at}: `{dir}` is already another route's call log");
    }
    Ok(Some(Arc::new(logs)))
}
