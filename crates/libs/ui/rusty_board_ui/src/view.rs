//! Board replies as display data. One parser per [`super::Read`]; each takes
//! the client's stdout. A malformed reply is an [`Error`], never a guess, so
//! the tab keeps its last good data and says why.

use rusty_json::Value;

/// Why a reply could not be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The text is not JSON.
    Json(String),
    /// A required field is missing or has the wrong type.
    Field(&'static str),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "the board's reply is not JSON: {e}"),
            Self::Field(n) => write!(f, "the board's reply has no usable `{n}`"),
        }
    }
}

type Res<T> = Result<T, Error>;

/// A board column, in display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub id: String,
    pub label: String,
    /// `backlog`, `queue`, `work`, `done` or `blocked`.
    pub kind: String,
    /// Where the board's workflow marks a move out of here as a gate (an
    /// owner's approval). Only the board's own `gate` flag counts.
    pub gates: Vec<String>,
}

/// A card as a list row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The board's stable id; empty if the reply had none.
    pub id: String,
    /// The card's revision on the board; higher is newer.
    pub rev: Option<u64>,
    pub number: Option<u64>,
    pub title: String,
    pub project: String,
    pub column: String,
    pub claim: Option<String>,
    pub tags: Vec<String>,
    /// Where the work stands; empty when unset.
    pub state: String,
}

/// One page of cards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub cards: Vec<Card>,
    /// Pass back as the next read's `cursor`; `None` on the last page.
    pub next: Option<String>,
}

/// A milestone with its cards' progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Milestone {
    pub title: String,
    pub total: u64,
    pub done: u64,
    pub blocked: u64,
    pub ready_to_close: bool,
    /// Closed (reached).
    pub closed: bool,
}

/// One comment on a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub by: String,
    pub kind: String,
    pub text: String,
    /// The comment's id, so a later one can `resolves` it; absent on old ones.
    pub id: Option<String>,
    /// The blocker or question this comment resolves.
    pub resolves: Option<String>,
}

/// One card as `card_get` returns it, with its recent comments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    /// The card's revision when read: what a move's `if_rev` fences on.
    pub rev: Option<u64>,
    pub number: Option<u64>,
    pub title: String,
    pub project: String,
    pub column: String,
    pub claim: Option<String>,
    pub state: String,
    pub summary: String,
    pub acceptance: String,
    pub tags: Vec<String>,
    pub notes: Vec<Note>,
    /// Comments older than the recent ones, not returned.
    pub omitted: usize,
    /// The `text_digest` of this read: what `card_approve` fences on.
    pub digest: String,
    /// Approvals the board holds pending on this card at its current column.
    pub waiting: Vec<Waiting>,
    /// Pull requests the response's top-level `refs` (beside `card`) name, each with the head it pins, if any.
    pub prs: Vec<PrRef>,
}

/// A pull request a card's refs name: `owner/repo#123`, and the head commit when
/// the ref pins one (`pr:owner/repo#123@<head>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrRef {
    pub pr: String,
    pub head: Option<String>,
}

/// An approval filed and waiting for the owner, from the card's own duties.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub to: String,
    /// The pull request head the filing was made for, if it named one.
    pub pr_head: Option<String>,
}

impl Detail {
    /// The open questions and blockers, as the card lists them: those with an
    /// id that no later comment resolves. A display aid for `resolves`; the
    /// board decides what a comment may resolve.
    pub fn open_asks(&self) -> Vec<&Note> {
        let done: Vec<&str> = self
            .notes
            .iter()
            .filter_map(|n| n.resolves.as_deref())
            .collect();
        self.notes
            .iter()
            .filter(|n| matches!(n.kind.as_str(), "question" | "blocker"))
            .filter(|n| n.id.as_deref().is_some_and(|id| !done.contains(&id)))
            .collect()
    }
}

/// What `board_events` said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    /// Events since the cursor asked for.
    pub count: usize,
    /// The cursor to ask from next; `None` for an empty log.
    pub cursor: Option<String>,
    /// The cursor was unknown: changes may have been missed, re-read all.
    pub resync: bool,
}

impl Changes {
    /// Whether the cards and progress must be read again.
    pub fn stale(&self) -> bool {
        self.count > 0 || self.resync
    }
}

fn root(text: &str) -> Res<Value> {
    Value::parse(text).map_err(|e| Error::Json(e.to_string()))
}

fn str_of(v: &Value, k: &'static str) -> Res<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(Error::Field(k))
}

fn list<'a>(v: &'a Value, k: &'static str) -> Res<&'a Vec<Value>> {
    v.get(k).and_then(Value::as_array).ok_or(Error::Field(k))
}

/// Project names from `board_projects`, sorted. The reply's `projects` map
/// names them; an older shape lists them under each repository in `repos`.
pub fn projects(text: &str) -> Res<Vec<String>> {
    let v = root(text)?;
    let mut names: Vec<String> = match v.get("projects").and_then(Value::as_object) {
        Some(m) => m.keys().cloned().collect(),
        None => v
            .get("repos")
            .and_then(Value::as_object)
            .ok_or(Error::Field("projects"))?
            .values()
            .filter_map(Value::as_object)
            .flat_map(|p| p.keys().cloned())
            .collect(),
    };
    names.sort();
    names.dedup();
    Ok(names)
}

/// Columns from `board_columns`, in the board's order.
pub fn columns(text: &str) -> Res<Vec<Column>> {
    let v = root(text)?;
    let gated: Vec<(&str, &str)> = v
        .get("transitions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|t| t.get("gate").and_then(Value::as_bool) == Some(true))
        .filter_map(|t| Some((t.get("from")?.as_str()?, t.get("to")?.as_str()?)))
        .collect();
    list(&v, "columns")?
        .iter()
        .map(|c| {
            let id = str_of(c, "id")?;
            let gates = gated
                .iter()
                .filter(|(from, _)| *from == id)
                .map(|(_, to)| (*to).to_owned())
                .collect();
            Ok(Column {
                id,
                label: str_of(c, "label")?,
                kind: str_of(c, "kind")?,
                gates,
            })
        })
        .collect()
}

/// One page of `board_list` summaries. One bad card refuses the page: a
/// half-shown column could hide work.
pub fn cards(text: &str) -> Res<Page> {
    let v = root(text)?;
    let cards = list(&v, "cards")?
        .iter()
        .map(|c| {
            Ok(Card {
                id: c
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                rev: c.get("rev").and_then(Value::as_u64),
                number: c.get("number").and_then(Value::as_u64),
                title: str_of(c, "title")?,
                project: str_of(c, "project")?,
                column: str_of(c, "column")?,
                claim: c.get("claim").and_then(Value::as_str).map(str::to_owned),
                tags: c
                    .get("tags")
                    .and_then(Value::as_array)
                    .map(|t| {
                        t.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
                state: c
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect::<Res<_>>()?;
    // Absent or null is the last page; a present non-text cursor is a bad reply.
    let next = match v.get("next_cursor") {
        None => None,
        Some(c) if c.is_null() => None,
        Some(c) => Some(c.as_str().ok_or(Error::Field("next_cursor"))?.to_owned()),
    };
    Ok(Page { cards, next })
}

/// Milestones from `board_milestones`.
pub fn milestones(text: &str) -> Res<Vec<Milestone>> {
    list(&root(text)?, "milestones")?
        .iter()
        .map(|m| {
            let p = m.get("progress").ok_or(Error::Field("progress"))?;
            let n = |k: &'static str| p.get(k).and_then(Value::as_u64).ok_or(Error::Field(k));
            Ok(Milestone {
                title: str_of(m, "title")?,
                total: n("total")?,
                done: n("done")?,
                blocked: n("blocked")?,
                ready_to_close: p
                    .get("ready_to_close")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                closed: m.get("done_ms").is_some_and(|d| !d.is_null()),
            })
        })
        .collect()
}

/// The change check from `board_events`.
pub fn changes(text: &str) -> Res<Changes> {
    let v = root(text)?;
    // The cursor is a number or text, depending on the board's log.
    let cursor = match v.get("cursor") {
        Some(c) if c.is_string() => c.as_str().map(str::to_owned),
        Some(c) if c.is_number() => c.as_u64().map(|n| n.to_string()),
        _ => None,
    };
    Ok(Changes {
        count: list(&v, "events")?.len(),
        cursor,
        resync: v.get("resync").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// The card from `card_get`: its fields and recent comments.
pub fn detail(text: &str) -> Res<Detail> {
    let root = root(text)?;
    let c = root.get("card").unwrap_or(&root);
    let opt = |k: &str| {
        c.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let strings = |k: &str| -> Vec<String> {
        c.get(k)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let notes = c
        .get("comments")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|n| Note {
                    by: str_of(n, "by").unwrap_or_default(),
                    kind: str_of(n, "kind").unwrap_or_else(|_| "note".into()),
                    text: str_of(n, "text").unwrap_or_default(),
                    id: str_of(n, "id").ok(),
                    resolves: str_of(n, "resolves").ok(),
                })
                .collect()
        })
        .unwrap_or_default();
    let omitted = [c, &root]
        .iter()
        .find_map(|v| v.get("comments_omitted").and_then(Value::as_u64))
        .unwrap_or(0) as usize;
    Ok(Detail {
        rev: c.get("rev").and_then(Value::as_u64),
        number: c.get("number").and_then(Value::as_u64),
        title: str_of(c, "title")?,
        project: opt("project"),
        column: opt("column"),
        claim: c.get("claim").and_then(Value::as_str).map(str::to_owned),
        state: opt("state"),
        summary: opt("summary"),
        acceptance: opt("acceptance"),
        tags: strings("tags"),
        notes,
        omitted,
        digest: root
            .get("text_digest")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        waiting: waiting(c),
        prs: pull_requests(&root),
    })
}

/// The pull requests in the `refs` of the `card_get` response (a sibling of
/// `card`, not inside it): `pr:owner/repo#N[@head]`, or a
/// `url:` ref that is a GitHub pull link, each once, in the order given.
fn pull_requests(root: &Value) -> Vec<PrRef> {
    let mut out: Vec<PrRef> = Vec::new();
    let refs = root
        .get("refs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    for r in refs.filter_map(|r| r.get("ref").and_then(Value::as_str)) {
        let Some(p) = pr_of(r) else { continue };
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

fn pr_of(r: &str) -> Option<PrRef> {
    if let Some(rest) = r.strip_prefix("pr:") {
        let (pr, head) = match rest.split_once('@') {
            Some((pr, h)) => (pr, Some(h).filter(|h| !h.is_empty() && *h != "latest")),
            None => (rest, None),
        };
        return Some(PrRef {
            pr: pr.to_owned(),
            head: head.map(str::to_owned),
        });
    }
    let path = r.strip_prefix("url:https://github.com/")?;
    let path = path.split(['?', '#']).next()?;
    let mut seg = path.split('/');
    let (owner, repo, kind, n) = (seg.next()?, seg.next()?, seg.next()?, seg.next()?);
    let numeric = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    (kind == "pull" && numeric && seg.next().is_none()).then(|| PrRef {
        pr: format!("{owner}/{repo}#{n}"),
        head: None,
    })
}

/// Pending, unexpired approvals the card's duties hold for its current column.
fn waiting(c: &Value) -> Vec<Waiting> {
    let at = c.get("column").and_then(Value::as_str).unwrap_or_default();
    let text = |d: &Value, k: &str| d.get(k).and_then(Value::as_str).map(str::to_owned);
    c.get("duties")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|d| d.get("duty").and_then(Value::as_str) == Some("approval"))
        .filter(|d| d.get("pending").and_then(Value::as_bool) == Some(true))
        .filter(|d| d.get("expired").and_then(Value::as_bool) != Some(true))
        .filter(|d| d.get("from").and_then(Value::as_str) == Some(at))
        .filter_map(|d| {
            Some(Waiting {
                to: text(d, "to")?,
                pr_head: text(d, "pr_head").filter(|h| !h.is_empty()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_come_from_the_projects_map_or_the_repos() {
        let new = r#"{"repos":{},"projects":{"wheelhouse":{},"mill_board":{}}}"#;
        assert_eq!(projects(new).unwrap(), ["mill_board", "wheelhouse"]);
        let old = r#"{"repos":{"r":{"b":["x"],"a":[]},"s":{"a":[]}}}"#;
        assert_eq!(projects(old).unwrap(), ["a", "b"]);
        assert_eq!(projects(r#"{"repos":{}}"#).unwrap(), Vec::<String>::new());
        assert_eq!(projects("{}"), Err(Error::Field("projects")));
    }

    #[test]
    fn columns_keep_the_boards_order() {
        let t = r#"{"columns":[{"id":"backlog","label":"Backlog","kind":"backlog"},
            {"id":"ready","label":"Ready","kind":"queue"}],"movement":"on"}"#;
        let c = columns(t).unwrap();
        assert_eq!(
            c.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["backlog", "ready"]
        );
        assert_eq!(c[1].kind, "queue");
        assert_eq!(
            columns(r#"{"columns":[{"id":"x"}]}"#),
            Err(Error::Field("label"))
        );
    }

    const PAGE: &str = r#"{"cards":[
        {"number":1706,"title":"Tab","project":"wheelhouse","column":"ready","claim":null,
         "tags":["gate:owner","gui"],"state":"design merged"},
        {"title":"No number","project":"wheelhouse","column":"backlog","claim":"claude#1","tags":[]}],
        "next_cursor":"abc","as_of_ms":5}"#;

    #[test]
    fn a_card_page_reads_rows_and_the_next_cursor() {
        let p = cards(PAGE).unwrap();
        assert_eq!(p.next.as_deref(), Some("abc"));
        assert_eq!(p.cards[0].number, Some(1706));
        assert_eq!(p.cards[0].tags, ["gate:owner", "gui"]);
        assert_eq!(p.cards[0].claim, None);
        assert_eq!(
            (p.cards[1].number, p.cards[1].claim.as_deref()),
            (None, Some("claude#1"))
        );
        assert_eq!(p.cards[1].state, "");
    }

    #[test]
    fn an_empty_board_is_an_empty_page() {
        let p = cards(r#"{"cards":[]}"#).unwrap();
        assert_eq!((p.cards.len(), p.next), (0, None));
    }

    #[test]
    fn a_cursor_of_the_wrong_type_is_refused_not_taken_for_the_last_page() {
        assert_eq!(
            cards(r#"{"cards":[],"next_cursor":42}"#),
            Err(Error::Field("next_cursor"))
        );
        assert_eq!(
            cards(r#"{"cards":[],"next_cursor":null}"#).unwrap().next,
            None
        );
    }

    #[test]
    fn one_bad_card_refuses_the_page() {
        let t =
            r#"{"cards":[{"title":"a","project":"p","column":"c"},{"project":"p","column":"c"}]}"#;
        assert_eq!(cards(t), Err(Error::Field("title")));
    }

    #[test]
    fn milestones_carry_progress() {
        let t = r#"{"milestones":[
            {"title":"M1","done_ms":null,"progress":{"total":4,"done":4,"blocked":0,"ready_to_close":true}},
            {"title":"M2","done_ms":9,"progress":{"total":2,"done":1,"blocked":1,"ready_to_close":false}}]}"#;
        let m = milestones(t).unwrap();
        assert_eq!(
            (m[0].done, m[0].total, m[0].ready_to_close, m[0].closed),
            (4, 4, true, false)
        );
        assert_eq!((m[1].blocked, m[1].closed), (1, true));
        assert_eq!(
            milestones(r#"{"milestones":[{"title":"x"}]}"#),
            Err(Error::Field("progress"))
        );
    }

    #[test]
    fn events_say_whether_to_read_again() {
        let quiet = changes(r#"{"events":[],"cursor":7,"resync":false}"#).unwrap();
        assert_eq!((quiet.cursor.as_deref(), quiet.stale()), (Some("7"), false));
        let busy = changes(r#"{"events":[{"id":8}],"cursor":"8","resync":false}"#).unwrap();
        assert!(busy.stale());
        let lost = changes(r#"{"events":[],"cursor":null,"resync":true}"#).unwrap();
        assert!(lost.stale() && lost.cursor.is_none());
    }

    #[test]
    fn replies_that_are_not_json_are_named() {
        assert!(matches!(cards("nope"), Err(Error::Json(_))));
        assert_eq!(changes("{}"), Err(Error::Field("events")));
    }

    #[test]
    fn a_card_reads_with_its_recent_comments() {
        let t = r#"{"card":{"rev":4,"number":7,"title":"T","project":"p","column":"ready","claim":"a#1",
            "state":"going","summary":"S","acceptance":"A","tags":["x"],
            "comments":[{"by":"me","kind":"decision","text":"yes"}]},"comments_omitted":2}"#;
        let d = detail(t).unwrap();
        assert_eq!((d.number, d.title.as_str(), d.omitted), (Some(7), "T", 2));
        assert_eq!(d.rev, Some(4));
        assert_eq!(d.claim.as_deref(), Some("a#1"));
        assert_eq!(d.notes[0].kind, "decision");
        assert_eq!(detail(r#"{"card":{}}"#), Err(Error::Field("title")));
    }

    #[test]
    fn open_asks_are_the_unresolved_questions_and_blockers_with_an_id() {
        let d = detail(
            r#"{"card":{"title":"T","comments":[
            {"by":"a","kind":"question","text":"q1","id":"q1"},
            {"by":"b","kind":"blocker","text":"b1","id":"b1"},
            {"by":"a","kind":"question","text":"q2","id":"q2"},
            {"by":"c","kind":"note","text":"n","id":"n1","resolves":"q2"},
            {"by":"c","kind":"decision","text":"d","id":"d1"},
            {"by":"o","kind":"question","text":"no id"}]}}"#,
        )
        .unwrap();
        let ids: Vec<_> = d.open_asks().iter().filter_map(|n| n.id.clone()).collect();
        assert_eq!(ids, ["q1", "b1"]);
    }

    #[test]
    fn columns_carry_only_the_boards_gate_flags() {
        let t = r#"{"columns":[{"id":"backlog","label":"B","kind":"backlog"},
            {"id":"ready","label":"R","kind":"queue"}],
            "transitions":[{"from":"backlog","to":"ready","cap":"approve","gate":true},
            {"from":"backlog","to":"blocked","cap":"move"},
            {"from":"ready","to":"done","cap":"close"}]}"#;
        let c = columns(t).unwrap();
        assert_eq!(c[0].gates, ["ready"]);
        assert!(c[1].gates.is_empty());
    }

    #[test]
    fn a_card_read_keeps_its_digest_and_live_pending_approvals_only() {
        let t = r#"{"text_digest":"03e5680676b8a12c","card":{"title":"T","column":"review","duties":[
            {"duty":"approval","pending":true,"from":"review","to":"done","pr_head":"abc"},
            {"duty":"approval","pending":true,"expired":true,"from":"review","to":"done","pr_head":"old"},
            {"duty":"approval","pending":true,"from":"other","to":"done"},
            {"duty":"approval","pending":false,"from":"review","to":"done"},
            {"duty":"review","pending":true,"from":"review","to":"done"}]}}"#;
        let d = detail(t).unwrap();
        assert_eq!(d.digest, "03e5680676b8a12c");
        assert_eq!(
            d.waiting,
            [Waiting {
                to: "done".into(),
                pr_head: Some("abc".into())
            }]
        );
        assert!(
            detail(r#"{"card":{"title":"T"}}"#)
                .unwrap()
                .digest
                .is_empty()
        );
    }
}
