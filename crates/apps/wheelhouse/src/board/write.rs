//! Writes the Mill Board tab may make (card #1809, slice W1 of
//! `docs/projects/wheelhouse/WRITE-ACTIONS.md`). Pure: no pixels, no I/O.
//!
//! [`Write`] is a closed enum, one variant per board operation the tab offers
//! (G1, G6): a variant is one op call, never composed and never retried. The
//! board decides whether it is allowed (G3); the tab shows its refusal text
//! unchanged. An answer that leaves the outcome unknown, or that voids what
//! Nano saw, leads to one re-read of the card and never to a second write
//! (G4, G5). [`Access`] only hides keys the credential cannot use.
//!
//! Move is wired in by W3 (#1811); Comment and Approve by W2 and W4.
#![allow(dead_code)] // wired by W2 to W4 (#1810 to #1812)

use rusty_json::{Map, Value};

use super::Read;
use super::view::Error;
use crate::lel::Reply;

/// What a comment is, as `card_comment` takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommentKind {
    Note,
    Question,
    Decision,
    Blocker,
}

impl CommentKind {
    /// The kinds a person writes, in the order the compose box cycles them.
    pub(crate) const WRITTEN: [Self; 4] =
        [Self::Note, Self::Question, Self::Decision, Self::Blocker];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Question => "question",
            Self::Decision => "decision",
            Self::Blocker => "blocker",
        }
    }
}

/// A write the tab may make. Nothing else can be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Write {
    /// `card_comment`.
    Comment {
        id: String,
        text: String,
        kind: CommentKind,
        /// An open question or blocker this comment answers.
        resolves: Option<String>,
    },
    /// `card_move`. `if_rev` is the card `rev` Nano saw: the board refuses
    /// the move, writing nothing, if the card changed since. Always sent.
    Move {
        id: String,
        to: String,
        state: Option<String>,
        if_rev: u64,
    },
    /// `card_approve`: `digest` is the `text_digest` of the `card_get` read
    /// the readback was drawn from, and `if_rev` that read's card `rev`. The
    /// digest does not cover the card's column, so `if_rev` is what binds the
    /// approval to the transition read back: the board refuses, writing
    /// nothing, if the card changed since. Always sent.
    Approve {
        id: String,
        to: String,
        digest: String,
        verbatim: String,
        source: String,
        /// Only if the card's own refs name one; never guessed.
        pr_head: Option<String>,
        if_rev: u64,
    },
    /// `inbox_act` (Let Em Loose, W5): `args` is the JSON that
    /// `lel::act::Request` builds, so its `rev` fence and `dry_run`-first rule
    /// stay where they are.
    InboxAct { args: String },
}

/// What a write is, for [`Access`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Comment,
    Move,
    Approve,
    InboxAct,
}

impl Write {
    /// The operation name the client's `--call` takes: one per variant.
    pub(crate) fn op(&self) -> &'static str {
        match self {
            Self::Comment { .. } => "card_comment",
            Self::Move { .. } => "card_move",
            Self::Approve { .. } => "card_approve",
            Self::InboxAct { .. } => "inbox_act",
        }
    }

    pub(crate) fn kind(&self) -> Kind {
        match self {
            Self::Comment { .. } => Kind::Comment,
            Self::Move { .. } => Kind::Move,
            Self::Approve { .. } => Kind::Approve,
            Self::InboxAct { .. } => Kind::InboxAct,
        }
    }

    /// The card the write is about; an inbox decision is about none.
    pub(crate) fn card(&self) -> Option<&str> {
        match self {
            Self::Comment { id, .. } | Self::Move { id, .. } | Self::Approve { id, .. } => Some(id),
            Self::InboxAct { .. } => None,
        }
    }

    /// The client's `--call-args` JSON: the board's own argument names, and
    /// optional ones only when set.
    pub(crate) fn args(&self) -> String {
        if let Self::InboxAct { args } = self {
            return args.clone();
        }
        let mut m = Map::new();
        if let Self::Move { if_rev, .. } | Self::Approve { if_rev, .. } = self {
            m.insert("if_rev".to_owned(), (*if_rev).into());
        }
        let mut put = |k: &str, v: &str| m.insert(k.to_owned(), v.into());
        match self {
            Self::Comment {
                id,
                text,
                kind,
                resolves,
            } => {
                put("id", id);
                put("text", text);
                put("kind", kind.name());
                if let Some(r) = resolves {
                    put("resolves", r);
                }
            }
            Self::Move { id, to, state, .. } => {
                put("id", id);
                put("to", to);
                if let Some(s) = state {
                    put("state", s);
                }
            }
            Self::Approve {
                id,
                to,
                digest,
                verbatim,
                source,
                pr_head,
                ..
            } => {
                put("id", id);
                put("to", to);
                put("digest", digest);
                put("verbatim", verbatim);
                put("source", source);
                if let Some(h) = pr_head {
                    put("pr_head", h);
                }
            }
            Self::InboxAct { .. } => {}
        }
        // A map of strings always serializes.
        rusty_json::to_string(&Value::Object(m)).unwrap_or_default()
    }

    /// The one read that follows `settled`: the card again, unless the board
    /// refused (nothing changed). A write is never sent twice.
    pub(crate) fn after(&self, settled: &Settled) -> Option<Read> {
        if matches!(settled, Settled::Refused(why) if !self.stale_rev(why)) {
            return None;
        }
        Some(Read::Card {
            id: self.card()?.to_owned(),
        })
    }

    /// Whether `why` is the board's refusal of a move or approval whose `if_rev` is old:
    /// nothing was written, but what Nano saw is out of date, so the card is
    /// read again (never the move resent).
    fn stale_rev(&self, why: &str) -> bool {
        matches!(self, Self::Move { .. } | Self::Approve { .. }) && why.contains(STALE_REV)
    }

    /// Reads the board's answer to this write.
    pub(crate) fn settle(&self, reply: &Reply) -> Settled {
        if !reply.ok {
            return refusal(reply);
        }
        let Ok(v) = Value::parse(&reply.body) else {
            return Settled::Unknown(reply.body.clone());
        };
        if !matches!(self, Self::Approve { .. }) {
            return Settled::Done;
        }
        match v.get("outcome").and_then(Value::as_str) {
            Some("moved") => Settled::Approved { moved: true },
            Some("recorded") => Settled::Approved { moved: false },
            Some("expired") => Settled::Stale,
            _ => Settled::Unknown(reply.body.clone()),
        }
    }
}

/// What the board said the card's text did to the digest fence.
const STALE: &str = "changed since it was read back";

/// What the board says when a move's `if_rev` no longer matches the card.
const STALE_REV: &str = "(if_rev)";

fn refusal(reply: &Reply) -> Settled {
    if reply.outcome_unknown() {
        Settled::Unknown(reply.body.clone())
    } else if reply.body.contains(STALE) {
        Settled::Stale
    } else {
        Settled::Refused(reply.body.clone())
    }
}

/// How one write ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Settled {
    /// The board accepted a comment or a move.
    Done,
    /// The board accepted an approval: `moved`, or `recorded` (filed, confirmed
    /// or kept for the PR head).
    Approved { moved: bool },
    /// What Nano saw is out of date (`outcome: expired`, or the digest
    /// refusal): the confirmation is void, read the card again.
    Stale,
    /// The board said no; its text, unchanged.
    Refused(String),
    /// A timeout, a lost pipe or an unreadable answer: the write may or may
    /// not have happened. The text is what came back.
    Unknown(String),
}

/// What the credential may do, from `board_whoami`. It only hides keys; the
/// board still refuses what the credential cannot do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Access {
    authenticated: bool,
    caps: Vec<String>,
}

impl Access {
    /// Reads a `board_whoami` reply.
    ///
    /// # Errors
    /// [`Error`] on text that is not JSON or has no `authenticated` flag.
    pub(crate) fn parse(text: &str) -> Result<Self, Error> {
        let v = Value::parse(text).map_err(|e| Error::Json(e.to_string()))?;
        let authenticated = v
            .get("authenticated")
            .and_then(Value::as_bool)
            .ok_or(Error::Field("authenticated"))?;
        let caps = v
            .get("capabilities")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            authenticated,
            caps,
        })
    }

    fn has(&self, cap: &str) -> bool {
        self.caps.iter().any(|c| c == cap)
    }

    /// Whether the write's key is shown. A comment needs a signed-in
    /// credential; a move some capability (the board checks which); an
    /// approval `approve` or `admin`.
    pub(crate) fn allows(&self, kind: Kind) -> bool {
        match kind {
            Kind::Comment => self.authenticated,
            Kind::Move => self.authenticated && !self.caps.is_empty(),
            Kind::Approve => self.authenticated && (self.has("approve") || self.has("admin")),
            Kind::InboxAct => self.authenticated && self.has("admin"),
        }
    }

    /// The tab says "read-only" when no write key is shown. Also the state
    /// before `board_whoami` has answered.
    pub(crate) fn read_only(&self) -> bool {
        ![Kind::Comment, Kind::Move, Kind::Approve]
            .into_iter()
            .any(|k| self.allows(k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALLS: &str = include_str!("testdata/write_calls.json");
    const REFUSALS: &str = include_str!("testdata/write_refusals.json");

    fn s(x: &str) -> String {
        x.to_owned()
    }

    /// One of each variant, optional arguments set and not.
    fn samples() -> Vec<Write> {
        let approve = |pr_head: Option<&str>| Write::Approve {
            id: s("#1809"),
            to: s("done"),
            digest: s("03e5680676b8a12c"),
            verbatim: s("Approve #1809?\nyes"),
            source: s("wheelhouse:board:card-1809:03e5680676b8a12c"),
            pr_head: pr_head.map(s),
            if_rev: 7,
        };
        vec![
            Write::Comment {
                id: s("#1809"),
                text: s("a \"quoted\" note"),
                kind: CommentKind::Note,
                resolves: None,
            },
            Write::Comment {
                id: s("#1809"),
                text: s("answered"),
                kind: CommentKind::Decision,
                resolves: Some(s("c3")),
            },
            Write::Move {
                id: s("#1809"),
                to: s("building"),
                state: None,
                if_rev: 3,
            },
            Write::Move {
                id: s("#1809"),
                to: s("blocked"),
                state: Some(s("waits")),
                if_rev: 4,
            },
            approve(None),
            approve(Some("abc123")),
            Write::InboxAct {
                args: s(r#"{"id":"T1/msg:12/3","rev":41,"dry_run":true,"action":"approve"}"#),
            },
            Write::InboxAct {
                args: s(
                    r#"{"id":"T1/msg:30/1","rev":7,"dry_run":false,"action":"reject","reason":"out of scope"}"#,
                ),
            },
            Write::InboxAct {
                args: s(
                    r#"{"id":"T1/msg:31/2","rev":9,"dry_run":false,"action":"choose","chosen":21}"#,
                ),
            },
        ]
    }

    fn ok(body: &str) -> Reply {
        Reply {
            ok: true,
            body: body.to_owned(),
        }
    }

    #[test]
    fn each_variant_is_one_named_op() {
        let ops: Vec<_> = samples().iter().map(Write::op).collect();
        assert_eq!(
            ops,
            [
                "card_comment",
                "card_comment",
                "card_move",
                "card_move",
                "card_approve",
                "card_approve",
                "inbox_act",
                "inbox_act",
                "inbox_act"
            ]
        );
    }

    #[test]
    fn the_client_argv_is_the_op_and_its_json_only() {
        let board = crate::lel::Board {
            client: "rusty_mill_board".into(),
            url: s("https://b.example"),
        };
        for w in samples() {
            assert_eq!(
                board.write_argv(&w),
                [
                    "--call",
                    w.op(),
                    "--call-args",
                    &w.args(),
                    "--board-url",
                    "https://b.example"
                ]
            );
        }
    }

    #[test]
    fn arguments_are_the_boards_names_and_only_set_options() {
        let args: Vec<Value> = samples()
            .iter()
            .map(|w| Value::parse(&w.args()).unwrap())
            .collect();
        assert!(args[0].get("resolves").is_none());
        assert_eq!(
            args[0].get("text").and_then(Value::as_str),
            Some("a \"quoted\" note")
        );
        assert_eq!(
            args[1].get("kind").and_then(Value::as_str),
            Some("decision")
        );
        assert!(args[2].get("state").is_none());
        assert_eq!(args[2].get("if_rev").and_then(Value::as_u64), Some(3));
        assert_eq!(args[3].get("if_rev").and_then(Value::as_u64), Some(4));
        assert!(args[4].get("pr_head").is_none());
        assert_eq!(
            args[5].get("pr_head").and_then(Value::as_str),
            Some("abc123")
        );
    }

    /// The board's `api::ops()` schemas are checked against this file by
    /// `rusty_mill_board/tests/wheelhouse_write_drift.rs`.
    #[test]
    fn the_golden_calls_are_what_the_variants_send() {
        let golden = Value::parse(CALLS).unwrap();
        let golden = golden.as_array().unwrap();
        let samples = samples();
        assert_eq!(golden.len(), samples.len(), "one golden call per sample");
        for (g, w) in golden.iter().zip(&samples) {
            assert_eq!(g.get("op").and_then(Value::as_str), Some(w.op()));
            assert_eq!(
                g.get("args"),
                Some(&Value::parse(&w.args()).unwrap()),
                "{w:?}"
            );
        }
    }

    #[test]
    fn a_comment_or_move_the_board_accepts_is_done() {
        let w = &samples()[0];
        assert_eq!(w.settle(&ok(r#"{"card":{"number":1809}}"#)), Settled::Done);
        assert_eq!(samples()[2].settle(&ok("{}")), Settled::Done);
    }

    #[test]
    fn an_approvals_outcome_is_read_in_the_boards_words() {
        let w = &samples()[4];
        let r = |o| ok(&format!(r#"{{"card":{{}},"outcome":"{o}"}}"#));
        assert_eq!(w.settle(&r("moved")), Settled::Approved { moved: true });
        assert_eq!(w.settle(&r("recorded")), Settled::Approved { moved: false });
        assert_eq!(w.settle(&r("expired")), Settled::Stale);
        assert!(matches!(w.settle(&r("maybe")), Settled::Unknown(_)));
        assert!(
            matches!(w.settle(&ok("{}")), Settled::Unknown(_)),
            "no outcome"
        );
        assert!(matches!(w.settle(&ok("not json")), Settled::Unknown(_)));
    }

    #[test]
    fn golden_refusals_are_shown_unchanged_and_stale_ones_void_the_confirmation() {
        let golden = Value::parse(REFUSALS).unwrap();
        let w = &samples()[4];
        for g in golden.as_array().unwrap() {
            let text = g.get("text").and_then(Value::as_str).unwrap();
            let stale = g.get("stale").and_then(Value::as_bool).unwrap();
            let got = w.settle(&Reply::failed(text));
            match (stale, got) {
                (true, Settled::Stale) => {}
                (false, Settled::Refused(t)) => assert_eq!(t, text),
                (_, other) => panic!("{text:?} settled as {other:?}"),
            }
        }
    }

    #[test]
    fn an_inbox_decision_is_sent_as_built_and_needs_no_card_read() {
        let w = &samples()[6];
        assert_eq!(w.kind(), Kind::InboxAct);
        assert_eq!(w.card(), None);
        assert_eq!(w.after(&Settled::Done), None);
        let who = |c: &str| {
            Access::parse(&format!(
                r#"{{"authenticated":true,"capabilities":["{c}"]}}"#
            ))
            .unwrap()
        };
        assert!(who("admin").allows(Kind::InboxAct));
        assert!(!who("approve").allows(Kind::InboxAct));
    }

    #[test]
    fn a_stale_or_unknown_answer_leads_to_one_read_and_no_second_write() {
        let w = &samples()[4];
        let card = Some(Read::Card { id: s("#1809") });
        for reply in [
            Reply::failed("The board did not answer within 40 s"),
            Reply::failed("The board did not answer in time"),
            Reply::failed("The board client left its output open"),
            Reply::failed(
                "the card's title or body changed since it was read back: read it back again",
            ),
            ok(r#"{"outcome":"expired"}"#),
        ] {
            let settled = w.settle(&reply);
            assert!(
                matches!(settled, Settled::Stale | Settled::Unknown(_)),
                "{reply:?}"
            );
            assert_eq!(w.after(&settled), card, "{reply:?}");
        }
        let refused = w.settle(&Reply::failed(
            "card_move: HTTP 403: requires capability Admin",
        ));
        assert_eq!(w.after(&refused), None, "a refusal changed nothing");
        assert_eq!(w.after(&Settled::Done), card, "re-read after every write");
    }

    #[test]
    fn a_stale_rev_refusal_is_shown_and_leads_to_one_read_never_a_resend() {
        let w = &samples()[2];
        let why = "card_move: HTTP 409: card is at rev 5, not the rev 3 you saw (if_rev); \
                   read the card again and confirm";
        let settled = w.settle(&Reply::failed(why));
        assert_eq!(settled, Settled::Refused(why.to_owned()));
        assert_eq!(w.after(&settled), Some(Read::Card { id: s("#1809") }));
        let other = w.settle(&Reply::failed(
            "card_move: HTTP 403: requires capability Admin",
        ));
        assert_eq!(w.after(&other), None, "an ordinary refusal changed nothing");
    }

    #[test]
    fn access_hides_what_the_credential_cannot_do() {
        let who = |json: &str| Access::parse(json).unwrap();
        let admin = who(
            r#"{"authenticated":true,"actor":"nano","capabilities":["admin","approve","triage"]}"#,
        );
        assert!(
            [Kind::Comment, Kind::Move, Kind::Approve]
                .iter()
                .all(|k| admin.allows(*k))
        );
        assert!(!admin.read_only());
        let builder = who(r#"{"authenticated":true,"capabilities":["build"]}"#);
        assert!(builder.allows(Kind::Comment) && builder.allows(Kind::Move));
        assert!(!builder.allows(Kind::Approve));
        let bare = who(r#"{"authenticated":true,"capabilities":[]}"#);
        assert!(bare.allows(Kind::Comment) && !bare.allows(Kind::Move));
        let anon = who(r#"{"authenticated":false,"note":"no per-model credential"}"#);
        assert!(anon.read_only());
        assert!(
            Access::default().read_only(),
            "read-only until whoami answers"
        );
    }

    #[test]
    fn a_bad_whoami_is_an_error() {
        assert!(matches!(Access::parse("nope"), Err(Error::Json(_))));
        assert_eq!(Access::parse("{}"), Err(Error::Field("authenticated")));
    }

    /// G3 and G6: an op name is written in `mod.rs` (reads) and here
    /// (writes), nowhere else in the tab.
    #[test]
    fn op_names_appear_only_in_the_read_and_write_tables() {
        for (file, src) in [
            ("host.rs", include_str!("host.rs")),
            ("paint.rs", include_str!("paint.rs")),
            ("tab.rs", include_str!("tab.rs")),
            ("view.rs", include_str!("view.rs")),
        ] {
            let code = src.split("#[cfg(test)]").next().unwrap_or(src);
            for op in ["\"card_", "\"board_", "\"inbox_", "\"approval_"] {
                assert!(!code.contains(op), "{file} names an op ({op})");
            }
        }
    }
}
