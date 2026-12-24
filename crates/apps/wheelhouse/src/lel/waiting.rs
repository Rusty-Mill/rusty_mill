//! "Waiting on you" pane (card #1871, slice 1): everything that waits on Nano
//! in three groups, as display rows.
//!
//! Pure view model, no UI and no I/O, like [`super::inbox`]. The inputs are
//! the replies the shell already gets from the board: `inbox_list` (parsed to
//! [`Row`]s) for **Decisions**, and `board_list` summaries for **Choose**
//! (tag `needs-nano`) and **Do** (tag `needs-hands-on`). Each group is oldest
//! first; an empty group says so in words, so silence never reads as "not
//! loaded". Dismiss is offered on Choose rows only (Nano, 2026-12-22); it is
//! built in a later slice. Design: `docs/projects/let-em-loose/1871-waiting-on-you-pane-design.md`.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the window paints the rows next (card #1871)")
)]

use rusty_json::Value;
use rusty_uuid::Uuid;

use super::Row;
use super::inbox::Item;

/// The three groups, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// An escalation in the decision inbox; decided in the LEL tab.
    Decisions,
    /// A card tagged `needs-nano`: Nano picks.
    Choose,
    /// A card tagged `needs-hands-on`: a step only Nano can do.
    Do,
}

impl Group {
    pub(crate) const ALL: [Self; 3] = [Self::Decisions, Self::Choose, Self::Do];

    /// The group's heading.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Decisions => "Decisions",
            Self::Choose => "Choose",
            Self::Do => "Do",
        }
    }

    /// What an empty group says.
    pub(crate) fn empty(self) -> &'static str {
        match self {
            Self::Decisions => "No decisions waiting",
            Self::Choose => "Nothing waiting on your choice",
            Self::Do => "No hands-on steps waiting",
        }
    }

    /// Whether a row of this group can be dismissed (Choose only).
    pub(crate) fn can_dismiss(self) -> bool {
        self == Self::Choose
    }
}

/// An open board card waiting on Nano, reduced to what the pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CardRow {
    /// The card's immutable identity: what a later write is addressed to.
    pub id: Uuid,
    pub number: u64,
    pub project: String,
    pub title: String,
    /// Where the work stands, in the card's own `state` line.
    pub step: Option<String>,
    /// The card's `rev`, the fence a later Dismiss sends.
    pub rev: u64,
    created_ms: u64,
}

/// Why a `board_list` reply could not be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// The text is not JSON.
    Json(String),
    /// The JSON is neither an array nor an object with a `cards` array.
    NotCards,
    /// Card `index` lacks a field, or it has the wrong type.
    Field { index: usize, name: &'static str },
    /// The reply is one page of more (`next_cursor` is set): showing it would
    /// hide cards, so the read is refused and the shell must page first.
    Paged,
    /// Two cards carry the same number: the reply cannot be trusted.
    Duplicate(u64),
    /// Two cards share one UUID `id` (however it is spelled).
    DuplicateId(String),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "the board reply is not JSON: {e}"),
            Self::NotCards => f.write_str("the board reply is not a list of cards"),
            Self::Field { index, name } => write!(f, "card {index} has no usable `{name}`"),
            Self::Paged => f.write_str("the board reply is only a page; read the rest first"),
            Self::Duplicate(n) => write!(f, "card #{n} is listed twice"),
            Self::DuplicateId(id) => write!(f, "card {id} is listed twice"),
        }
    }
}

/// Parses a `board_list` summary reply (a bare array, or `{"cards": [...]}`),
/// keeping the cards that carry `tag`, oldest first. Done cards are left out:
/// nothing waits on them. One malformed card, a duplicate number or a paged
/// reply refuses the read, as for the inbox: a half-shown list could hide a
/// card.
///
/// # Errors
/// [`Error`] on text that is not JSON, not cards, a paged reply, a repeated
/// number or UUID `id` (even on a card the tag filter would drop), a card
/// without a parseable UUID `id`, a non-numeric `number`,
/// a kept card without one (unnumbered cards are otherwise fine), a kept card
/// without a string `project`, a card without a
/// list of string `tags`, a non-string `column`, or a kept card
/// missing `title`, `rev` or `created_ms`.
pub(crate) fn parse_cards(text: &str, tag: &str) -> Result<Vec<CardRow>, Error> {
    let value = Value::parse(text).map_err(|e| Error::Json(e.to_string()))?;
    let cards = value
        .as_array()
        .or_else(|| value.get("cards").and_then(Value::as_array))
        .ok_or(Error::NotCards)?;
    if value.get("next_cursor").is_some_and(|c| !c.is_null()) {
        return Err(Error::Paged);
    }
    let mut rows: Vec<CardRow> = Vec::new();
    let mut seen: Vec<u64> = Vec::new();
    let mut ids: Vec<Uuid> = Vec::new();
    for (index, v) in cards.iter().enumerate() {
        let miss = |name| Error::Field { index, name };
        // Identity, tags and column are read on every card, so a malformed
        // card cannot slip out through the filter and leave a false empty list.
        let c = card_of(v, index)?;
        if ids.contains(&c.id) {
            let raw = v.get("id").and_then(Value::as_str).unwrap_or_default();
            return Err(Error::DuplicateId(raw.to_owned()));
        }
        ids.push(c.id);
        if let Some(n) = c.number {
            if seen.contains(&n) {
                return Err(Error::Duplicate(n));
            }
            seen.push(n);
        }
        let tagged = c.tags.iter().any(|t| t == tag);
        let column = c.column.as_str();
        if !tagged || column == "done" {
            continue;
        }
        rows.push(CardRow {
            id: c.id,
            number: c.number.ok_or(miss("number"))?,
            project: c.project.clone().ok_or(miss("project"))?,
            title: v
                .get("title")
                .and_then(Value::as_str)
                .ok_or(miss("title"))?
                .to_owned(),
            step: step(v.get("state")).ok_or(miss("state"))?,
            rev: v.get("rev").and_then(Value::as_u64).ok_or(miss("rev"))?,
            created_ms: v
                .get("created_ms")
                .and_then(Value::as_u64)
                .ok_or(miss("created_ms"))?,
        });
    }
    rows.sort_by_key(|r| (r.created_ms, r.number));
    Ok(rows)
}

/// The identity and typed fields every card reply must carry, however it was
/// asked for (a `board_list` entry or a `card_get` card).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Card {
    pub id: Uuid,
    /// Null until the board numbers a card made in rusty_tick.
    pub number: Option<u64>,
    /// `None` when the card has no `project` field.
    pub project: Option<String>,
    pub tags: Vec<String>,
    pub column: String,
}

/// Reads [`Card`] from one card object, strictly: a UUID `id` (parsed, so two
/// spellings are one card), a numeric or null `number`, a list of string
/// `tags` and a string `column`. `index` only names the card in the error.
///
/// # Errors
/// [`Error::Field`] for the first field that is missing or mistyped.
pub(crate) fn card_of(v: &Value, index: usize) -> Result<Card, Error> {
    let miss = |name| Error::Field { index, name };
    let raw = v.get("id").and_then(Value::as_str).ok_or(miss("id"))?;
    let id: Uuid = raw.parse().map_err(|_| miss("id"))?;
    // The board leaves `number` null until it numbers a card made in
    // rusty_tick: a missing one is legal, a present one must be a number.
    let number = match v.get("number").filter(|n| !n.is_null()) {
        None => None,
        Some(n) => Some(n.as_u64().ok_or(miss("number"))?),
    };
    let project = match v.get("project") {
        None => None,
        Some(p) => Some(p.as_str().ok_or(miss("project"))?.to_owned()),
    };
    let tags = v
        .get("tags")
        .and_then(Value::as_array)
        .ok_or(miss("tags"))?
        .iter()
        .map(|t| t.as_str().map(str::to_owned).ok_or(miss("tags")))
        .collect::<Result<Vec<_>, _>>()?;
    let column = v
        .get("column")
        .and_then(Value::as_str)
        .ok_or(miss("column"))?
        .to_owned();
    Ok(Card {
        id,
        number,
        project,
        tags,
        column,
    })
}

/// A card's `state` line: absent, null, empty or blank is no step; a string is
/// the step; any other type is a malformed card (`None`), never "no step".
fn step(state: Option<&Value>) -> Option<Option<String>> {
    let Some(x) = state.filter(|x| !x.is_null()) else {
        return Some(None);
    };
    let s = x.as_str()?.trim();
    Some((!s.is_empty()).then(|| s.to_owned()))
}

/// What a card row says when its card has no `state` line.
pub(crate) const NO_STEP: &str = "No step recorded on the card";

/// A card's immutable identity, number and project, as `board_list` showed them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CardKey {
    pub id: Uuid,
    pub number: u64,
    pub project: String,
}

/// One displayed row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub group: Group,
    /// The board card behind a Choose or Do row: what a write is addressed to.
    pub card: Option<CardKey>,
    /// The inbox escalation id, or `#<card number>`.
    pub id: String,
    pub title: String,
    /// The exact step, or why it waits.
    pub step: String,
}

/// The pane: the three groups and a keyboard selection across all rows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Pane {
    lines: Vec<Line>,
    selected: usize,
}

impl Pane {
    /// Builds the pane from fresh reads, keeping the selection on the same
    /// row when `prev` shows it still waits; else on the same position
    /// (clamped), so the cursor never jumps to the top.
    pub(crate) fn new(
        decisions: &[Row],
        choose: &[CardRow],
        todo: &[CardRow],
        prev: Option<&Self>,
    ) -> Self {
        let card = |g, c: &CardRow| Line {
            group: g,
            card: Some(CardKey {
                id: c.id,
                number: c.number,
                project: c.project.clone(),
            }),
            id: format!("#{}", c.number),
            title: c.title.clone(),
            step: c.step.clone().unwrap_or_else(|| NO_STEP.to_owned()),
        };
        let lines: Vec<Line> = decisions
            .iter()
            .map(|r| {
                let i = Item::new(r);
                Line {
                    group: Group::Decisions,
                    card: None,
                    id: i.id,
                    step: i.detail.unwrap_or(i.reason),
                    title: i.title,
                }
            })
            // A card tagged both ways waits on hands-on work: show it once, in
            // Do, where it cannot be dismissed (design: "A card with both tags").
            .chain(
                choose
                    .iter()
                    .filter(|c| !todo.iter().any(|t| t.number == c.number))
                    .map(|c| card(Group::Choose, c)),
            )
            .chain(todo.iter().map(|c| card(Group::Do, c)))
            .collect();
        let selected = prev
            .and_then(|p| {
                let was = p.selected()?;
                lines
                    .iter()
                    .position(|l| l.group == was.group && l.id == was.id)
                    .or(Some(p.selected))
            })
            .map_or(0, |i| i.min(lines.len().saturating_sub(1)));
        Self { lines, selected }
    }

    /// The rows of one group, in order.
    pub(crate) fn group(&self, g: Group) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(move |l| l.group == g)
    }

    /// The text for a group with no rows; `None` when it has some.
    pub(crate) fn empty_note(&self, g: Group) -> Option<&'static str> {
        self.group(g).next().is_none().then(|| g.empty())
    }

    /// Every row waiting, across the groups; also the chip's count.
    pub(crate) fn len(&self) -> usize {
        self.lines.len()
    }

    pub(crate) fn selected(&self) -> Option<&Line> {
        self.lines.get(self.selected)
    }

    /// Moves the selection `delta` rows, wrapping. No-op when empty.
    pub(crate) fn step(&mut self, delta: isize) {
        let n = self.lines.len() as isize;
        if n > 0 {
            self.selected = (self.selected as isize + delta).rem_euclid(n) as usize;
        }
    }

    /// The strip chip's text.
    pub(crate) fn chip(&self) -> String {
        match self.len() {
            0 => "Nothing waiting on you".to_owned(),
            1 => "1 thing waiting on you".to_owned(),
            n => format!("{n} things waiting on you"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lel::parse;

    const INBOX: &str = include_str!("testdata/lel_inbox.json");

    const CARDS: &str = r#"{"cards":[
        {"id":"00000000-0000-4000-8000-000000000001","number":7,"title":"Pick the colour","rev":3,"project":"p","created_ms":200,"column":"ready","tags":["needs-nano"],"state":"Two options on the card"},
        {"id":"00000000-0000-4000-8000-000000000002","number":5,"title":"Old pick","rev":1,"project":"p","created_ms":100,"column":"ready","tags":["needs-nano","gui"]},
        {"id":"00000000-0000-4000-8000-000000000003","number":9,"title":"Shipped","rev":2,"project":"p","created_ms":50,"column":"done","tags":["needs-nano"],"state":"Done"},
        {"id":"00000000-0000-4000-8000-000000000004","number":3,"title":"Other tag","rev":2,"project":"p","created_ms":10,"column":"ready","tags":["needs-hands-on"]}
    ],"next_cursor":null}"#;
    const TAG: &str = "needs-nano";

    fn pane() -> Pane {
        let rows = parse(INBOX).unwrap();
        let cards = parse_cards(CARDS, TAG).unwrap();
        let todo = parse_cards(CARDS, "needs-hands-on").unwrap();
        Pane::new(&rows, &cards, &todo, None)
    }

    #[test]
    fn cards_come_oldest_first_and_done_ones_are_left_out() {
        let c = parse_cards(CARDS, TAG).unwrap();
        let [a, b] = &c[..] else { panic!("{c:?}") };
        assert_eq!((a.number, b.number), (5, 7));
        assert_eq!(a.step, None);
        assert_eq!(b.step.as_deref(), Some("Two options on the card"));
        assert_eq!(b.rev, 3);
    }

    #[test]
    fn a_bare_array_reads_like_a_wrapped_one() {
        let bare = r#"[{"id":"00000000-0000-4000-8000-000000000005","number":1,"title":"A","rev":1,"project":"p","created_ms":1,"tags":["needs-nano"],"column":"ready"}]"#;
        assert_eq!(parse_cards(bare, TAG).unwrap().len(), 1);
    }

    #[test]
    fn only_cards_with_the_groups_tag_are_taken() {
        let c = parse_cards(CARDS, "needs-hands-on").unwrap();
        assert_eq!(c.iter().map(|r| r.number).collect::<Vec<_>>(), [3]);
        assert!(parse_cards(CARDS, "nope").unwrap().is_empty());
    }

    #[test]
    fn a_state_of_the_wrong_type_refuses_the_read_but_blank_ones_do_not() {
        let card = |state: &str| {
            format!(
                "[{{\"id\":\"00000000-0000-4000-8000-000000000000\",\"number\":1,\"title\":\"A\",\"rev\":1,\"project\":\"p\",\"created_ms\":1,\"tags\":[\"needs-nano\"],\"column\":\"ready\"{state}}}]"
            )
        };
        for ok in [
            "",
            ",\"state\":null",
            ",\"state\":\"\"",
            ",\"state\":\"  \"",
        ] {
            assert_eq!(parse_cards(&card(ok), TAG).unwrap()[0].step, None, "{ok}");
        }
        for bad in [",\"state\":42", ",\"state\":[]", ",\"state\":{}"] {
            let want = Err(Error::Field {
                index: 0,
                name: "state",
            });
            assert_eq!(parse_cards(&card(bad), TAG), want, "{bad}");
        }
    }

    #[test]
    fn a_malformed_card_cannot_vanish_through_the_filter() {
        let one = |extra: &str| {
            format!(r#"[{{"id":"00000000-0000-4000-8000-000000000006","number":1{extra}}}]"#)
        };
        for (extra, name) in [
            ("", "tags"),
            (r#","tags":"needs-nano""#, "tags"),
            (r#","tags":[1]"#, "tags"),
            (r#","tags":["needs-nano",42]"#, "tags"),
            (r#","tags":["x"]"#, "column"),
            (r#","tags":["x"],"column":null"#, "column"),
            (r#","tags":["x"],"column":7"#, "column"),
        ] {
            assert_eq!(
                parse_cards(&one(extra), TAG),
                Err(Error::Field { index: 0, name }),
                "{extra}"
            );
        }
        for bad in [r#","number":"1""#, r#","number":-1"#] {
            let c = format!(
                r#"[{{"id":"00000000-0000-4000-8000-000000000007","tags":[],"column":"ready"{bad}}}]"#
            );
            let want = Err(Error::Field {
                index: 0,
                name: "number",
            });
            assert_eq!(parse_cards(&c, TAG), want, "{bad}");
        }
    }

    #[test]
    fn an_unnumbered_card_is_fine_unless_it_is_the_one_we_would_show() {
        let other = r#"{"id":"00000000-0000-4000-8000-000000000008","tags":["x"],"column":"ready","number":null}"#;
        let done = r#"{"id":"00000000-0000-4000-8000-000000000009","tags":["needs-nano"],"column":"done"}"#;
        let list = format!("[{other},{done}]");
        assert!(parse_cards(&list, TAG).unwrap().is_empty());
        let kept = r#"{"id":"00000000-0000-4000-8000-000000000010","tags":["needs-nano"],"column":"ready","title":"A","rev":1,"project":"p","created_ms":1}"#;
        assert_eq!(
            parse_cards(&format!("[{other},{kept}]"), TAG),
            Err(Error::Field {
                index: 1,
                name: "number"
            })
        );
    }

    #[test]
    fn a_repeated_number_refuses_even_when_one_copy_is_filtered_out() {
        let dup = r#"[{"id":"00000000-0000-4000-8000-000000000011","number":1,"tags":["needs-nano"],"column":"ready","title":"A","rev":1,"project":"p","created_ms":1},
                      {"id":"00000000-0000-4000-8000-000000000012","number":1,"tags":["other"],"column":"ready"}]"#;
        assert_eq!(parse_cards(dup, TAG), Err(Error::Duplicate(1)));
    }

    #[test]
    fn a_card_needs_a_uuid_and_one_uuid_is_one_card() {
        let no_id = r#"[{"number":1,"tags":["x"],"column":"ready"}]"#;
        assert_eq!(
            parse_cards(no_id, TAG),
            Err(Error::Field {
                index: 0,
                name: "id"
            })
        );
        let same = r#"[{"id":"00000000-0000-4000-8000-0000000000aa","number":1,"tags":["x"],"column":"ready"},
                       {"id":"00000000-0000-4000-8000-0000000000aa","number":2,"tags":["needs-nano"],"column":"ready","title":"T","rev":1,"project":"p","created_ms":1}]"#;
        assert_eq!(
            parse_cards(same, TAG),
            Err(Error::DuplicateId(
                "00000000-0000-4000-8000-0000000000aa".into()
            ))
        );
        let unnumbered = r#"[{"id":"00000000-0000-4000-8000-0000000000aa","number":null,"tags":["x"],"column":"ready"},
                             {"id":"00000000-0000-4000-8000-0000000000aa","number":2,"tags":["x"],"column":"ready"}]"#;
        assert_eq!(
            parse_cards(unnumbered, TAG),
            Err(Error::DuplicateId(
                "00000000-0000-4000-8000-0000000000aa".into()
            ))
        );
    }

    #[test]
    fn an_id_must_be_a_uuid_and_spellings_of_one_uuid_are_one_card() {
        for bad in ["u1", "", "0000000000004000800000000000000a"] {
            let c = format!(r#"[{{"id":"{bad}","tags":["x"],"column":"ready"}}]"#);
            let want = Err(Error::Field {
                index: 0,
                name: "id",
            });
            assert_eq!(parse_cards(&c, TAG), want, "{bad}");
        }
        let (lo, up) = (
            "00000000-0000-4000-8000-0000000000ab",
            "00000000-0000-4000-8000-0000000000AB",
        );
        let c = format!(
            r#"[{{"id":"{lo}","tags":["x"],"column":"ready"}},{{"id":"{up}","tags":["x"],"column":"ready"}}]"#
        );
        assert_eq!(parse_cards(&c, TAG), Err(Error::DuplicateId(up.into())));
    }

    #[test]
    fn a_kept_card_needs_a_string_project_and_a_dropped_one_may_lack_it() {
        let card = |project: &str| {
            format!(
                r#"[{{"id":"00000000-0000-4000-8000-000000000020","number":1,"title":"A","rev":1,"created_ms":1,{project}"tags":["needs-nano"],"column":"ready"}}]"#
            )
        };
        let want = Err(Error::Field {
            index: 0,
            name: "project",
        });
        assert_eq!(parse_cards(&card(""), TAG), want);
        assert_eq!(parse_cards(&card(r#""project":3,"#), TAG), want);
        assert_eq!(
            parse_cards(&card(r#""project":"p","#), TAG).unwrap()[0].project,
            "p"
        );
        assert_eq!(parse_cards(&card(""), "other"), Ok(vec![]));
    }

    #[test]
    fn a_paged_reply_is_refused_not_shown_short() {
        let paged = r#"{"cards":[],"next_cursor":"abc"}"#;
        assert_eq!(parse_cards(paged, TAG), Err(Error::Paged));
        let last = r#"{"cards":[],"next_cursor":null}"#;
        assert!(parse_cards(last, TAG).unwrap().is_empty());
    }

    #[test]
    fn a_repeated_number_refuses_the_read() {
        let dup = r#"[{"id":"00000000-0000-4000-8000-000000000013","number":1,"title":"A","rev":1,"project":"p","created_ms":1,"tags":["needs-nano"],"column":"ready"},
                      {"id":"00000000-0000-4000-8000-000000000014","number":1,"title":"B","rev":2,"project":"p","created_ms":2,"tags":["needs-nano"],"column":"ready"}]"#;
        assert_eq!(parse_cards(dup, TAG), Err(Error::Duplicate(1)));
    }

    #[test]
    fn the_rev_a_later_dismiss_is_fenced_on_is_the_one_read() {
        let c = parse_cards(CARDS, TAG).unwrap();
        assert_eq!(
            c.iter().map(|r| (r.number, r.rev)).collect::<Vec<_>>(),
            [(5, 1), (7, 3)]
        );
    }

    #[test]
    fn one_bad_card_refuses_the_whole_read() {
        let bad = r#"[{"id":"00000000-0000-4000-8000-000000000015","number":1,"title":"A","rev":1,"project":"p","created_ms":1,"tags":["needs-nano"],"column":"ready"},{"id":"00000000-0000-4000-8000-000000000016","title":"B","rev":1,"project":"p","created_ms":2,"tags":["needs-nano"],"column":"ready"}]"#;
        assert_eq!(
            parse_cards(bad, TAG),
            Err(Error::Field {
                index: 1,
                name: "number"
            })
        );
        assert_eq!(parse_cards("{}", TAG), Err(Error::NotCards));
        assert!(matches!(parse_cards("nope", TAG), Err(Error::Json(_))));
    }

    #[test]
    fn rows_land_in_their_groups_with_the_exact_step() {
        let p = pane();
        assert_eq!(p.group(Group::Decisions).count(), 3);
        let choose: Vec<_> = p.group(Group::Choose).collect();
        assert_eq!(choose[0].id, "#5");
        assert_eq!(choose[0].step, NO_STEP);
        assert_eq!(choose[1].step, "Two options on the card");
        assert_eq!(p.group(Group::Do).count(), 1);
        assert_eq!(p.len(), 3 + 2 + 1);
    }

    #[test]
    fn an_empty_group_says_so() {
        let p = Pane::new(&[], &[], &[], None);
        for g in Group::ALL {
            assert_eq!(p.empty_note(g), Some(g.empty()));
        }
        assert!(p.selected().is_none());
        assert_eq!(p.chip(), "Nothing waiting on you");
        assert_eq!(pane().empty_note(Group::Do), None);
    }

    #[test]
    fn the_groups_read_in_order() {
        let t: Vec<_> = Group::ALL.iter().map(|g| g.title()).collect();
        assert_eq!(t, ["Decisions", "Choose", "Do"]);
    }

    #[test]
    fn only_choose_rows_can_be_dismissed() {
        assert!(Group::Choose.can_dismiss());
        assert!(!Group::Decisions.can_dismiss());
        assert!(!Group::Do.can_dismiss());
    }

    #[test]
    fn selection_wraps_across_groups() {
        let mut p = pane();
        p.step(-1);
        assert_eq!(p.selected().unwrap().group, Group::Do);
        p.step(1);
        assert_eq!(p.selected().unwrap().group, Group::Decisions);
    }

    #[test]
    fn refresh_keeps_the_selection_on_the_same_row() {
        let rows = parse(INBOX).unwrap();
        let cards = parse_cards(CARDS, TAG).unwrap();
        let mut p = Pane::new(&rows, &cards, &[], None);
        for _ in 0..3 {
            p.step(1);
        }
        assert_eq!(p.selected().unwrap().id, "#5");
        // A decision above it was settled: the selection follows the card.
        let after = Pane::new(&rows[1..], &cards, &[], Some(&p));
        assert_eq!(after.selected().unwrap().id, "#5");
        // Its own row left: the position holds, clamped to the new end.
        let gone = Pane::new(&rows, &cards[1..], &[], Some(&p));
        assert_eq!(gone.selected().unwrap().id, "#7");
    }

    #[test]
    fn the_chip_counts_in_words() {
        assert_eq!(pane().chip(), "6 things waiting on you");
    }

    #[test]
    fn a_card_with_both_tags_is_shown_once_in_do_and_cannot_be_dismissed() {
        let row = |n: u64| CardRow {
            id: Uuid::from_bytes([n as u8; 16]),
            number: n,
            project: "p".to_owned(),
            title: format!("c{n}"),
            step: None,
            rev: 1,
            created_ms: n,
        };
        let pane = Pane::new(&[], &[row(1), row(2)], &[row(2)], None);
        assert_eq!(pane.len(), 2);
        assert_eq!(
            pane.group(Group::Choose)
                .map(|l| l.id.as_str())
                .collect::<Vec<_>>(),
            ["#1"]
        );
        assert_eq!(
            pane.group(Group::Do)
                .map(|l| l.id.as_str())
                .collect::<Vec<_>>(),
            ["#2"]
        );
        assert!(!Group::Do.can_dismiss());
    }
}
