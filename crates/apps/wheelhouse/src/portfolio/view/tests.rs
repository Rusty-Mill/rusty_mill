use super::*;
use crate::portfolio::{Basis, EntityKind};

struct Fake {
    entities: Result<Page<Entity>, SourceError>,
    findings: Result<Page<Finding>, SourceError>,
}

impl PortfolioSource for Fake {
    fn entities(&self) -> Result<Page<Entity>, SourceError> {
        self.entities.clone()
    }
    fn findings(&self) -> Result<Page<Finding>, SourceError> {
        self.findings.clone()
    }
}

fn page<T>(items: Vec<T>) -> Page<T> {
    Page {
        items,
        partial: false,
        more: false,
    }
}

fn ent(id: &str) -> Entity {
    Entity {
        id: id.into(),
        kind: EntityKind::Project,
        label: id.into(),
    }
}

fn finding(kind: FindingKind) -> Finding {
    Finding {
        kind,
        subject: "alpha".into(),
        repositories: vec!["a/alpha".into()],
        evidence: vec!["repo:a/alpha".into()],
        basis: Some(Basis::Observed),
        hedged: true,
        since: None,
        window_days: None,
    }
}

fn fake(e: Vec<Entity>, f: Vec<Finding>) -> Fake {
    Fake {
        entities: Ok(page(e)),
        findings: Ok(page(f)),
    }
}

fn failing(err: SourceError) -> Fake {
    Fake {
        entities: Err(err.clone()),
        findings: Err(err),
    }
}

fn ready(v: View) -> Snapshot {
    match v {
        View::Ready(s) => s,
        other => panic!("not ready: {other:?}"),
    }
}

#[test]
fn happy_path_is_ready() {
    let s = ready(View::Loading.refresh(
        &fake(vec![ent("a")], vec![finding(FindingKind::Duplicate)]),
        10,
    ));
    assert_eq!((s.entities.len(), s.findings.len(), s.hidden), (1, 1, 0));
    assert_eq!(s.as_of, 10);
    assert!(!s.partial && !s.truncated);
    assert_eq!(s.grant_size, None);
}

#[test]
fn nothing_to_show_is_empty() {
    assert_eq!(
        View::Loading.refresh(&fake(vec![], vec![]), 7),
        View::Empty { as_of: 7 }
    );
}

#[test]
fn error_text_is_plain_and_bounded() {
    let v = View::Loading.refresh(
        &failing(SourceError::Failed(format!(
            "<b>bad</b>\n\u{1b}[0m{}",
            "x".repeat(500)
        ))),
        1,
    );
    let View::Failed { reason, last } = v else {
        panic!("not failed")
    };
    assert!(last.is_none());
    assert!(!reason.contains('\n') && !reason.contains('\u{1b}'));
    assert_eq!(reason.chars().count(), REASON_MAX);
}

#[test]
fn wrong_schema_and_binding_mismatch_fail_closed_with_instruction() {
    let View::Failed { reason, .. } = View::Loading.refresh(&failing(SourceError::Schema(3)), 1)
    else {
        panic!()
    };
    assert!(reason.contains("schema version 3"));
    let View::Failed { reason, .. } = View::Loading.refresh(&failing(SourceError::Binding), 1)
    else {
        panic!()
    };
    assert!(reason.contains("run development and derive again"));
}

#[test]
fn failure_keeps_the_last_good_snapshot_and_survives_a_second_failure() {
    let good = View::Loading.refresh(&fake(vec![ent("a")], vec![]), 5);
    let failed = good.refresh(&failing(SourceError::Failed("down".into())), 9);
    let View::Failed {
        last: Some(last), ..
    } = &failed
    else {
        panic!()
    };
    assert_eq!(last.as_of, 5);
    let again = failed.refresh(&failing(SourceError::Failed("down".into())), 12);
    let View::Failed {
        last: Some(last), ..
    } = &again
    else {
        panic!()
    };
    assert_eq!(last.as_of, 5);
}

#[test]
fn partial_and_truncated_are_flagged_not_failed() {
    let f = Fake {
        entities: Ok(Page {
            items: vec![ent("a")],
            partial: false,
            more: true,
        }),
        findings: Ok(Page {
            items: vec![],
            partial: true,
            more: false,
        }),
    };
    let s = ready(View::Loading.refresh(&f, 1));
    assert!(s.partial && s.truncated);
}

#[test]
fn items_without_evidence_or_hedge_are_hidden_and_counted() {
    let mut no_evidence = finding(FindingKind::Duplicate);
    no_evidence.evidence.clear();
    let mut unhedged = finding(FindingKind::Consolidation);
    unhedged.hedged = false;
    let s = ready(View::Loading.refresh(
        &fake(
            vec![ent("a")],
            vec![finding(FindingKind::Link), no_evidence, unhedged],
        ),
        1,
    ));
    assert_eq!((s.findings.len(), s.hidden), (1, 2));
}

#[test]
fn only_hidden_findings_still_show_the_count() {
    let mut f = finding(FindingKind::Duplicate);
    f.evidence.clear();
    let s = ready(View::Loading.refresh(&fake(vec![], vec![f]), 1));
    assert_eq!((s.findings.len(), s.hidden), (0, 1));
}

#[test]
fn stale_after_the_window_and_refresh_on_show() {
    let v = View::Loading.refresh(&fake(vec![ent("a")], vec![]), 100);
    assert!(!v.wants_refresh(100 + STALE_SECS));
    assert!(v.wants_refresh(101 + STALE_SECS));
    assert!(
        View::Failed {
            reason: String::new(),
            last: None
        }
        .wants_refresh(0)
    );
    assert!(
        !View::Unconfigured {
            missing: "cli".into()
        }
        .wants_refresh(u64::MAX)
    );
    assert!(!View::Loading.wants_refresh(u64::MAX));
    assert!(View::Empty { as_of: 0 }.wants_refresh(STALE_SECS + 1));
}

#[test]
fn wording_never_says_duplicate_alone_or_abandoned() {
    let mut dormant = finding(FindingKind::Dormancy);
    dormant.since = Some("2026-01-02".into());
    dormant.window_days = Some(180);
    assert_eq!(
        headline(&dormant),
        "No activity since 2026-01-02 (window 180 days): alpha"
    );
    for k in [
        FindingKind::Duplicate,
        FindingKind::Consolidation,
        FindingKind::Dormancy,
        FindingKind::Activity,
        FindingKind::Link,
    ] {
        let h = headline(&finding(k)).to_lowercase();
        assert!(!h.contains("abandon"), "{h}");
        if h.contains("duplicate") {
            assert!(h.contains("candidate"), "{h}");
        }
    }
    assert_eq!(
        headline(&finding(FindingKind::Dormancy)),
        "No activity observed: alpha"
    );
}

#[test]
fn an_incomplete_empty_read_is_not_a_confirmed_empty_portfolio() {
    for (partial, more) in [(true, false), (false, true)] {
        let f = Fake {
            entities: Ok(page(vec![])),
            findings: Ok(Page {
                items: vec![],
                partial,
                more,
            }),
        };
        let s = ready(View::Loading.refresh(&f, 1));
        assert_eq!((s.partial, s.truncated), (partial, more));
    }
}
