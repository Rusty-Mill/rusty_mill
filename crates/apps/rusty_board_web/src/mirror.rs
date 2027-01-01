//! The page's accessibility mirror (card #1835): the tab's [`Shown`] as JSON.
//!
//! A canvas has no text for a screen reader or find-in-page. The page builds
//! a visually hidden DOM from this JSON on every change (`www/mirror.js`, with
//! `textContent` only: card text is the board's, never markup). Pure and
//! read-only: it names what is on screen, and nothing it says can write.
use rusty_board_ui::tab::{Head, Line, Shown, Status, Stone};

/// The JSON text of `s`: one object, strings escaped.
pub fn json(s: &Shown) -> String {
    let (kind, why) = match &s.status {
        Status::Loading => ("loading", ""),
        Status::Ready => ("ready", ""),
        Status::Failed(why) => ("failed", why.as_str()),
        Status::Wrote(said) => ("wrote", said.as_str()),
    };
    let mut o = String::from("{");
    field(&mut o, "project", &quote(&s.project));
    field(&mut o, "status", &quote(kind));
    field(&mut o, "why", &quote(why));
    field(&mut o, "heads", &list(&s.heads, head));
    field(&mut o, "lines", &list(&s.lines, line));
    field(&mut o, "needs", &list(&s.needs, line));
    field(&mut o, "needs_total", &s.needs_total.to_string());
    field(&mut o, "stones", &list(&s.stones, stone));
    let detail = s
        .detail
        .as_ref()
        .map_or("null".to_owned(), |d| list(d, |t: &String| quote(t)));
    field(&mut o, "detail", &detail);
    let toast = s.over.toast.as_deref().map_or("null".to_owned(), quote);
    o.push_str(&format!("\"toast\":{toast}}}"));
    o
}

fn field(o: &mut String, key: &str, value: &str) {
    o.push_str(&format!("\"{key}\":{value},"));
}

fn list<T>(items: &[T], each: impl Fn(&T) -> String) -> String {
    format!("[{}]", items.iter().map(each).collect::<Vec<_>>().join(","))
}

fn head(h: &Head) -> String {
    format!(
        "{{\"label\":{},\"count\":{},\"picked\":{}}}",
        quote(&h.label),
        h.count,
        h.picked
    )
}

fn line(l: &Line) -> String {
    format!(
        "{{\"id\":{},\"title\":{},\"detail\":{},\"picked\":{}}}",
        quote(&l.id),
        quote(&l.title),
        quote(&l.detail),
        l.picked
    )
}

fn stone(m: &Stone) -> String {
    format!(
        "{{\"title\":{},\"done\":{},\"total\":{},\"blocked\":{}}}",
        quote(&m.title),
        m.done,
        m.total,
        m.blocked
    )
}

/// A JSON string literal.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_board_ui::tab::Over;

    fn shown() -> Shown {
        Shown {
            project: "wheel\"house".to_owned(),
            needs: vec![Line {
                id: "c-ask".to_owned(),
                title: "Ask".to_owned(),
                detail: String::new(),
                picked: false,
            }],
            needs_total: 4,
            stones: vec![Stone {
                title: "M1".to_owned(),
                done: 2,
                total: 5,
                blocked: 1,
            }],
            heads: vec![Head {
                label: "Ready".to_owned(),
                count: 1,
                picked: true,
            }],
            lines: vec![Line {
                id: "c-1".to_owned(),
                title: "<b>First</b>\nline".to_owned(),
                detail: "#1".to_owned(),
                picked: true,
            }],
            status: Status::Failed("no token".to_owned()),
            detail: Some(vec!["a".to_owned(), "b".to_owned()]),
            backend: None,
            over: Over::default(),
        }
    }

    #[test]
    fn the_mirror_is_valid_json_holding_everything_on_screen() {
        let text = json(&shown());
        assert!(text.starts_with('{') && text.ends_with('}'), "{text}");
        for want in [
            r#""project":"wheel\"house""#,
            r#""status":"failed""#,
            r#""why":"no token""#,
            r#""label":"Ready","count":1,"picked":true"#,
            r#""id":"c-1","title":"<b>First</b>\nline""#,
            r#""needs_total":4"#,
            r#""done":2,"total":5,"blocked":1"#,
            r#""detail":["a","b"]"#,
            r#""toast":null"#,
        ] {
            assert!(text.contains(want), "{want} in {text}");
        }
    }

    #[test]
    fn no_open_card_is_null_and_a_toast_is_text() {
        let mut s = shown();
        s.detail = None;
        s.over.toast = Some("Moved".to_owned());
        let text = json(&s);
        assert!(
            text.contains(r#""detail":null"#) && text.contains(r#""toast":"Moved""#),
            "{text}"
        );
    }
}
