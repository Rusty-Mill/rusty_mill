//! The board's answer to one call, shared by the controller and the host that
//! runs the board client.

/// The board's answer to one call: its reply on success, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub ok: bool,
    pub body: String,
}

impl Reply {
    pub fn failed(why: impl Into<String>) -> Self {
        Self {
            ok: false,
            body: why.into(),
        }
    }

    /// Whether this failure leaves a write's outcome unknown: the board may
    /// have applied it before the client gave up. Only the board's own 4xx
    /// refusal (`OP: HTTP 4xx: why`) and a client that never started prove
    /// nothing was written; a timeout, lost pipe, transport error or 5xx does
    /// not, so anything else counts as unknown (a re-read is harmless).
    pub fn outcome_unknown(&self) -> bool {
        !self.ok && !(self.body.starts_with(NOT_STARTED) || refused_by_board(&self.body))
    }
}

/// What the board client's runner says when the client program could not be run.
pub const NOT_STARTED: &str = "Could not start the board client";

/// `OP: HTTP 4xx: why`, the client's text for a board refusal.
fn refused_by_board(text: &str) -> bool {
    let Some((_, rest)) = text.split_once(": HTTP 4") else {
        return false;
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    digits == 2 && rest[digits..].starts_with(": ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_board_refusal_or_a_client_that_never_started_proves_nothing_was_written() {
        for why in [
            "The board did not answer in time",
            "The board did not answer within 40 s",
            "The board client left its output open",
            "The board's reply is over 4 MiB",
            "request timed out",
            "card_move: HTTP 502: bad gateway",
            "card_move: HTTP 4xx: odd",
            "card_move: HTTP 4000: odd",
            "",
        ] {
            assert!(Reply::failed(why).outcome_unknown(), "{why:?}");
        }
        for why in [
            "Could not start the board client `x`: not found",
            "card_move: HTTP 403: requires capability Admin",
            "card_approve: HTTP 400: a merge approval needs pr_head",
        ] {
            assert!(!Reply::failed(why).outcome_unknown(), "{why}");
        }
        let ok = Reply {
            ok: true,
            body: "The board did not answer".into(),
        };
        assert!(!ok.outcome_unknown());
    }
}
