//! `--call OP`: one board `/api/<op>` request from the command line.
//!
//! The Let Em Loose tab (#1416) spawns this instead of holding a token or an
//! HTTP client itself: it prints the JSON reply on success and fails with the
//! status and body otherwise.

use std::time::Duration;

use crate::http::Http;

/// How long one call may take.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The URL and JSON body of a call. `args` is a JSON object, `{}` when empty.
///
/// # Errors
/// If `op` is not lowercase letters and `_`, or `args` is not a JSON object.
pub fn request(base: &str, op: &str, args: Option<&str>) -> Result<(String, String), String> {
    if op.is_empty() || !op.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
        return Err(format!("`{op}` is not an operation name"));
    }
    let body = args.unwrap_or("{}");
    match serde_json::from_str::<serde_json::Value>(body) {
        Ok(v) if v.is_object() => {}
        Ok(_) => return Err("--call-args must be a JSON object".to_owned()),
        Err(e) => return Err(format!("--call-args is not JSON: {e}")),
    }
    Ok((
        format!("{}/api/{op}", base.trim_end_matches('/')),
        body.to_owned(),
    ))
}

/// Sends the call with `token` as a bearer and returns the reply body.
///
/// # Errors
/// On a bad `op` or `args`, a transport failure, or a non-2xx status (named,
/// with the body).
pub fn call(base: &str, token: &str, op: &str, args: Option<&str>) -> Result<String, String> {
    let (url, body) = request(base, op, args)?;
    let auth = format!("Bearer {token}");
    let (status, reply) = Http::new(TIMEOUT)?.send(
        "POST",
        &url,
        &[("Authorization", auth.as_str())],
        Some(body),
    )?;
    if (200..300).contains(&status) {
        Ok(reply)
    } else {
        Err(format!("{op}: HTTP {status}: {reply}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_url_and_defaults_the_body() {
        let (url, body) = request("http://h:1/", "inbox_list", None).expect("valid call");
        assert_eq!(url, "http://h:1/api/inbox_list");
        assert_eq!(body, "{}");
    }

    #[test]
    fn passes_object_args_through() {
        let (_, body) =
            request("http://h", "lel_claims", Some(r#"{"task":"t1"}"#)).expect("valid call");
        assert_eq!(body, r#"{"task":"t1"}"#);
    }

    #[test]
    fn refuses_a_path_in_the_op() {
        for op in ["", "../x", "a/b", "Inbox", "a b"] {
            assert!(request("http://h", op, None).is_err(), "{op}");
        }
    }

    #[test]
    fn refuses_args_that_are_not_an_object() {
        assert!(request("http://h", "x", Some("[1]")).is_err());
        assert!(request("http://h", "x", Some("{")).is_err());
    }
}
