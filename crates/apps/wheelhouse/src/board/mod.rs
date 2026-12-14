//! The Mill Board tab (card #1706, slices S1 and S2): what it may ask the board, how it reads the answers, the controller and the hosted tab. The model is pure: no pixels, no I/O, no store.
//!
//! [`Read`] is a closed enum of the board's read operations, so a write cannot
//! be asked for by mistake. The window runs one through the board client
//! (`rusty_mill_board --call OP`, no token in the GUI) and hands the reply to
//! the matching `view` parser.

// Milestones and events are read from S3 and S4 (#1706).

use rusty_json::{Map, Value};

pub use host::BoardHost;
pub(crate) use write::Write;

mod host;
mod paint;
pub(crate) mod tab;
pub(crate) mod view;
pub(crate) mod write;

/// A read the tab may make. Nothing here changes the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Read {
    /// `board_projects`: the projects the credential may see.
    Projects,
    /// `board_columns`: column ids, order and kinds.
    Columns,
    /// `board_list`: card summaries, one page.
    Cards {
        project: String,
        column: Option<String>,
        tag: Option<String>,
        /// A previous page's `next_cursor`.
        cursor: Option<String>,
    },
    /// `board_milestones` of one project, with their progress.
    Milestones { project: String },
    /// `board_events`: what changed since `after`, or the log's end.
    Events { after: Option<String> },
    /// `card_get`: one card with its recent comments.
    Card { id: String },
    /// `board_whoami`: what the credential may do (see [`write::Access`]).
    #[allow(dead_code)] // sent by the tab in W2 (#1810)
    Whoami,
}

/// Cards per `board_list` page.
const PAGE: u64 = 100;

impl Read {
    /// The operation name the client's `--call` takes.
    pub(crate) fn op(&self) -> &'static str {
        match self {
            Self::Projects => "board_projects",
            Self::Columns => "board_columns",
            Self::Cards { .. } => "board_list",
            Self::Milestones { .. } => "board_milestones",
            Self::Events { .. } => "board_events",
            Self::Card { .. } => "card_get",
            Self::Whoami => "board_whoami",
        }
    }

    /// The client's `--call-args` JSON, if the call takes any.
    pub(crate) fn args(&self) -> Option<String> {
        let mut m = Map::new();
        let mut put = |k: &str, v: Value| m.insert(k.to_owned(), v);
        match self {
            Self::Projects | Self::Columns | Self::Whoami => return None,
            Self::Cards {
                project,
                column,
                tag,
                cursor,
            } => {
                put("project", project.as_str().into());
                put("limit", PAGE.into());
                for (k, v) in [("column", column), ("tag", tag), ("cursor", cursor)] {
                    if let Some(v) = v {
                        put(k, v.as_str().into());
                    }
                }
            }
            Self::Milestones { project } => {
                put("project", project.as_str().into());
            }
            Self::Events { after: Some(a) } => {
                put("after", a.as_str().into());
            }
            Self::Card { id } => {
                put("id", id.as_str().into());
                put("history", "recent".into());
            }
            Self::Events { after: None } => {
                put("tail", true.into());
            }
        }
        rusty_json::to_string(&Value::Object(m)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cards(column: Option<&str>, cursor: Option<&str>) -> Read {
        Read::Cards {
            project: "wheelhouse".into(),
            column: column.map(Into::into),
            tag: None,
            cursor: cursor.map(Into::into),
        }
    }

    #[test]
    fn plain_reads_take_no_arguments() {
        assert_eq!(
            (Read::Projects.op(), Read::Projects.args()),
            ("board_projects", None)
        );
        assert_eq!(
            (Read::Columns.op(), Read::Columns.args()),
            ("board_columns", None)
        );
        assert_eq!(
            (Read::Whoami.op(), Read::Whoami.args()),
            ("board_whoami", None)
        );
    }

    #[test]
    fn a_card_page_names_project_limit_and_filters() {
        let r = cards(Some("ready"), Some("c1"));
        assert_eq!(r.op(), "board_list");
        let a = Value::parse(&r.args().unwrap()).unwrap();
        assert_eq!(a.get("project").and_then(Value::as_str), Some("wheelhouse"));
        assert_eq!(a.get("limit").and_then(Value::as_u64), Some(PAGE));
        assert_eq!(a.get("column").and_then(Value::as_str), Some("ready"));
        assert_eq!(a.get("cursor").and_then(Value::as_str), Some("c1"));
        assert!(a.get("tag").is_none());
    }

    #[test]
    fn arguments_are_escaped() {
        let r = Read::Milestones {
            project: "a\"b".into(),
        };
        let a = Value::parse(&r.args().unwrap()).unwrap();
        assert_eq!(a.get("project").and_then(Value::as_str), Some("a\"b"));
    }

    #[test]
    fn a_card_read_asks_for_recent_history() {
        let r = Read::Card { id: "u1".into() };
        assert_eq!(r.op(), "card_get");
        let a = Value::parse(&r.args().unwrap()).unwrap();
        assert_eq!(a.get("id").and_then(Value::as_str), Some("u1"));
        assert_eq!(a.get("history").and_then(Value::as_str), Some("recent"));
    }

    #[test]
    fn events_tail_without_a_cursor_and_follow_with_one() {
        let tail = Value::parse(&Read::Events { after: None }.args().unwrap()).unwrap();
        assert_eq!(tail.get("tail").and_then(Value::as_bool), Some(true));
        let next = Read::Events {
            after: Some("42".into()),
        };
        let a = Value::parse(&next.args().unwrap()).unwrap();
        assert_eq!(a.get("after").and_then(Value::as_str), Some("42"));
        assert!(a.get("tail").is_none());
    }
}
