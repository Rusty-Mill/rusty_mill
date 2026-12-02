//! The seed-task seal's pure core (#1456, D303, D304, D305,
//! D338): step 3 of the design, judged
//! from BBP data and listings the shell gathered. Nothing here reads a
//! repo, runs a command or stores anything.
//!
//! [`plan`] checks coverage (3.1, 3.2) and builds the manifest's ordered
//! diffs (3.3). The shell applies them to the baseline and runs
//! `survey.collect`; [`listing`] checks each run's output. [`collect`]
//! binds the ids to files and claims (3.4) and returns the [`Seal`], whose
//! [`Seal::digest`] is the manifest digest. Every check fails closed and
//! names every failure, not only the first. Ids already listed at the
//! baseline are the first seed's `pre_existing` tests: evidence for no
//! claim, but they must stay listed. Re-seed inheritance (D306) is a later
//! slice.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use rusty_bbp::{ArtId, MsgId, Sha256};

use crate::survey::Line;

/// Failures, every one found, in check order.
pub type Failures = Vec<String>;

/// What a Survey claim covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sort {
    /// An intent line, by its [`Line::hash`].
    Line(String),
    /// A base-behaviour claim.
    Base,
}

/// Where a claim stands at the seal's BBP revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Accepted,
    /// Dropped; `by_nano` when Nano's own human principal dropped it.
    Dropped {
        by_nano: bool,
    },
    /// Any other state, by name.
    Unsettled(String),
}

/// One stored diff a candidate lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub id: ArtId,
    /// The candidate artifact the diff was first stored with.
    pub owner: ArtId,
    /// The paths it adds, changes or deletes.
    pub paths: Vec<String>,
}

/// A claim's current candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cand {
    pub id: ArtId,
    /// The commit the candidate was built on.
    pub base: String,
    /// In the candidate's own list order.
    pub diffs: Vec<Diff>,
}

/// One Survey claim as the seal reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub id: MsgId,
    pub sort: Sort,
    pub standing: Standing,
    pub candidate: Option<Cand>,
}

/// The checked plan: what to apply, and to what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The shared base of every accepted candidate.
    pub baseline: String,
    /// `(claim, candidate artifact)`, ascending by claim id.
    pub picks: Vec<(MsgId, ArtId)>,
    /// Each diff once, in apply order.
    pub diffs: Vec<ArtId>,
    /// Lines Nano dropped, reported as uncovered.
    pub uncovered: Vec<String>,
    /// The checked intent lines' coverage keys (`<section>/<text>`), in
    /// order: the sealed intent.
    pub lines: Vec<String>,
    /// Accepted claims whose new ids count as evidence: every base claim
    /// and each line claim for a current line.
    pub live: BTreeSet<MsgId>,
    /// Each candidate's own diffs' paths: the file map's source.
    own: BTreeMap<MsgId, BTreeSet<String>>,
}

/// Check coverage and build the manifest's diffs.
///
/// `protected` is the seed task's frozen `protected` match; it is a seam
/// until orch can read the frozen profile set.
///
/// # Errors
///
/// Every failure: a line with no claim, an unsettled claim, a line claim
/// dropped by anyone but Nano, an accepted claim with no candidate,
/// candidates on different bases, a diff path outside `protected`.
pub fn plan(
    lines: &[Line],
    claims: &[Claim],
    protected: &dyn Fn(&str) -> bool,
) -> Result<Plan, Failures> {
    let mut fail = Failures::new();
    let uncovered = coverage(lines, claims, &mut fail);
    let mut accepted: Vec<&Claim> = claims
        .iter()
        .filter(|c| c.standing == Standing::Accepted)
        .collect();
    accepted.sort_by_key(|c| c.id);
    let picked: Vec<(MsgId, &Cand)> = accepted
        .iter()
        .filter_map(|c| match &c.candidate {
            Some(k) => Some((c.id, k)),
            None => {
                fail.push(format!(
                    "accepted claim {} has no current candidate",
                    c.id.0
                ));
                None
            }
        })
        .collect();
    let bases: BTreeSet<&str> = picked.iter().map(|(_, k)| k.base.as_str()).collect();
    if bases.len() > 1 {
        let all: Vec<&str> = bases.iter().copied().collect();
        fail.push(format!(
            "accepted candidates differ in base: {}",
            all.join(", ")
        ));
    }
    let diffs = order(&picked, protected, &mut fail);
    let current: BTreeSet<String> = lines.iter().map(Line::hash).collect();
    let live = accepted
        .iter()
        .filter(|c| match &c.sort {
            Sort::Base => true,
            Sort::Line(h) => current.contains(h),
        })
        .map(|c| c.id)
        .collect();
    match (fail.is_empty(), bases.into_iter().next()) {
        (true, Some(b)) => Ok(Plan {
            baseline: b.to_owned(),
            picks: picked.iter().map(|(c, k)| (*c, k.id)).collect(),
            diffs,
            uncovered,
            live,
            lines: lines.iter().map(Line::key).collect(),
            own: own_paths(&picked),
        }),
        (true, None) => Err(vec!["no accepted candidate to seal".to_owned()]),
        (false, _) => Err(fail),
    }
}

/// 3.1 and 3.2: returns the lines Nano dropped.
fn coverage(lines: &[Line], claims: &[Claim], fail: &mut Failures) -> Vec<String> {
    for c in claims {
        let n = c.id.0;
        match (&c.sort, &c.standing) {
            (_, Standing::Unsettled(s)) => fail.push(format!("claim {n} is {s}, not settled")),
            (Sort::Line(_), Standing::Dropped { by_nano: false }) => fail.push(format!(
                "claim {n} was dropped by an agent; Nano must decide it"
            )),
            _ => {}
        }
    }
    let mut uncovered = Vec::new();
    for l in lines {
        let h = l.hash();
        let mine: Vec<&Claim> = claims
            .iter()
            .filter(|c| c.sort == Sort::Line(h.clone()))
            .collect();
        let accepted = mine.iter().any(|c| c.standing == Standing::Accepted);
        let nano = mine
            .iter()
            .all(|c| c.standing == Standing::Dropped { by_nano: true });
        match (mine.is_empty(), accepted, nano) {
            (true, _, _) => fail.push(format!("line {:?} has no survey claim", l.id)),
            (false, false, true) => uncovered.push(l.id.clone()),
            _ => {}
        }
    }
    uncovered
}

/// 3.3: each diff once, claims ascending, each candidate's list order.
fn order(
    picked: &[(MsgId, &Cand)],
    protected: &dyn Fn(&str) -> bool,
    fail: &mut Failures,
) -> Vec<ArtId> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (_, k) in picked {
        for d in &k.diffs {
            if !seen.insert(d.id) {
                continue;
            }
            for p in d.paths.iter().filter(|p| !protected(p)) {
                fail.push(format!(
                    "candidate {} diff {} touches unprotected {p:?}",
                    k.id.0, d.id.0
                ));
            }
            out.push(d.id);
        }
    }
    out
}

fn own_paths(picked: &[(MsgId, &Cand)]) -> BTreeMap<MsgId, BTreeSet<String>> {
    picked
        .iter()
        .map(|(c, k)| {
            let paths = k
                .diffs
                .iter()
                .filter(|d| d.owner == k.id)
                .flat_map(|d| d.paths.iter().cloned())
                .collect();
            (*c, paths)
        })
        .collect()
}

/// Check one `collect` run's output: one test id per line.
///
/// # Errors
///
/// Empty output, a blank line or a line printed twice.
pub fn listing(stdout: &str) -> Result<Vec<String>, String> {
    let mut seen = BTreeSet::new();
    for l in stdout.lines() {
        let id = l.trim_end_matches('\r');
        if id.trim().is_empty() {
            return Err("listing has a blank line".to_owned());
        }
        if !seen.insert(id.to_owned()) {
            return Err(format!("listing prints {id:?} twice"));
        }
    }
    match seen.is_empty() {
        true => Err("listing is empty".to_owned()),
        false => Ok(stdout
            .lines()
            .map(|l| l.trim_end_matches('\r').to_owned())
            .collect()),
    }
}

/// What the shell collected on the seal tree and at the baseline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listings {
    /// Files under `tests/frozen/**` that differ from the baseline.
    pub changed: Vec<String>,
    /// Ids per file, for every file under `tests/frozen/**` in the seal tree.
    pub seal: BTreeMap<String, Vec<String>>,
    /// Ids per file at the baseline, for the same files where they exist.
    pub base: BTreeMap<String, Vec<String>>,
    /// The whole-listing run on `tests/frozen`.
    pub whole: Vec<String>,
    /// `(path, sha256)` of every protected file in the seal tree.
    pub files: Vec<(String, Sha256)>,
}

/// One evidence triple: a claim, a file, a test id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Evidence {
    pub claim: MsgId,
    pub file: String,
    pub id: String,
}

/// A passed seal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seal {
    pub plan: Plan,
    /// The frozen intent: the brief's sha256; its lines are `plan.lines`.
    pub brief: Sha256,
    pub files: Vec<(String, Sha256)>,
    /// `(file, test id)`, sorted.
    pub full: Vec<(String, String)>,
    /// `(file, test id)` already listed at the baseline, sorted: the
    /// project's own frozen tests, evidence for no claim (design, "Pre-existing
    /// tests are not orphans").
    pub pre_existing: Vec<(String, String)>,
    pub evidence: Vec<Evidence>,
}

/// Bind every listed id to a file and every new id to a claim (3.4).
///
/// # Errors
///
/// Every failure: a changed file owned by no candidate or by two, an id
/// under two files, the whole listing and the per-file listings differing
/// as sets, an accepted claim with no new id, an orphan id, a pre-existing
/// id no longer listed.
pub fn collect(plan: Plan, brief: Sha256, got: Listings) -> Result<Seal, Failures> {
    let mut fail = Failures::new();
    let map = file_map(&plan, &got.changed, &mut fail);
    let full = full_listing(&got, &mut fail);
    let files = protected_files(got.files, &mut fail);
    let pre_existing = pre_existing(&got.base, &full, &mut fail);
    let mut evidence = Vec::new();
    for (file, claim) in &map {
        let before: BTreeSet<&String> = got.base.get(file).into_iter().flatten().collect();
        let fresh = got
            .seal
            .get(file)
            .into_iter()
            .flatten()
            .filter(|id| !before.contains(id));
        evidence.extend(fresh.map(|id| Evidence {
            claim: *claim,
            file: file.clone(),
            id: id.clone(),
        }));
    }
    evidence.sort();
    for (c, _) in &plan.picks {
        if !evidence.iter().any(|e| e.claim == *c) {
            fail.push(format!("accepted claim {} has no new test id", c.0));
        }
    }
    let proven: BTreeSet<(&str, &str)> = evidence
        .iter()
        .filter(|e| plan.live.contains(&e.claim))
        .map(|e| (e.file.as_str(), e.id.as_str()))
        .collect();
    let kept: BTreeSet<(&str, &str)> = pre_existing
        .iter()
        .map(|(f, id)| (f.as_str(), id.as_str()))
        .collect();
    for (f, id) in &full {
        let pair = (f.as_str(), id.as_str());
        if !proven.contains(&pair) && !kept.contains(&pair) {
            fail.push(format!("orphan test {id:?} in {f:?}"));
        }
    }
    match fail.is_empty() {
        true => Ok(Seal {
            plan,
            brief,
            files,
            full,
            pre_existing,
            evidence,
        }),
        false => Err(fail),
    }
}

/// Every `(file, id)` listed at the baseline, sorted; one missing from the
/// seal's full listing fails closed.
fn pre_existing(
    base: &BTreeMap<String, Vec<String>>,
    full: &[(String, String)],
    fail: &mut Failures,
) -> Vec<(String, String)> {
    let mut pre: Vec<(String, String)> = base
        .iter()
        .flat_map(|(f, ids)| ids.iter().map(move |id| (f.clone(), id.clone())))
        .collect();
    pre.sort();
    pre.dedup();
    for (f, id) in pre.iter().filter(|p| full.binary_search(p).is_err()) {
        fail.push(format!(
            "pre-existing test {id:?} in {f:?} is no longer listed"
        ));
    }
    pre
}

/// The protected files sorted by path, so the digest doesn't depend on the
/// shell's enumeration order; a path listed twice fails.
fn protected_files(mut files: Vec<(String, Sha256)>, fail: &mut Failures) -> Vec<(String, Sha256)> {
    files.sort();
    for w in files.windows(2).filter(|w| w[0].0 == w[1].0) {
        fail.push(format!("protected file {:?} is listed twice", w[0].0));
    }
    files
}

/// Each changed file to the one claim whose candidate's own diffs touch it.
fn file_map(plan: &Plan, changed: &[String], fail: &mut Failures) -> BTreeMap<String, MsgId> {
    let mut map = BTreeMap::new();
    for f in changed {
        let owners: Vec<MsgId> = plan
            .own
            .iter()
            .filter(|(_, paths)| paths.contains(f))
            .map(|(c, _)| *c)
            .collect();
        match owners.as_slice() {
            [one] => {
                map.insert(f.clone(), *one);
            }
            [] => fail.push(format!("changed file {f:?} is in no candidate's own diffs")),
            _ => fail.push(format!(
                "changed file {f:?} is in the own diffs of {} candidates",
                owners.len()
            )),
        }
    }
    map
}

/// The per-file `(file, id)` pairs, cross-checked against the whole run.
fn full_listing(got: &Listings, fail: &mut Failures) -> Vec<(String, String)> {
    let mut by_id: BTreeMap<&str, &str> = BTreeMap::new();
    let mut full = Vec::new();
    for (f, ids) in &got.seal {
        for id in ids {
            match by_id.insert(id, f) {
                Some(other) if other != f => {
                    fail.push(format!("test {id:?} is listed under {other:?} and {f:?}"))
                }
                _ => full.push((f.clone(), id.clone())),
            }
        }
    }
    let whole: BTreeSet<&str> = got.whole.iter().map(String::as_str).collect();
    for id in whole.iter().filter(|id| !by_id.contains_key(*id)) {
        fail.push(format!("test {id:?} has no file binding"));
    }
    for id in by_id.keys().filter(|id| !whole.contains(*id)) {
        fail.push(format!("test {id:?} is missing from the whole listing"));
    }
    full.sort();
    full
}

impl Seal {
    /// The manifest digest: sha256 of a canonical text of everything the
    /// seal records, one tagged, debug-quoted record per line.
    pub fn digest(&self) -> Sha256 {
        let mut t = format!(
            "seal v1\nbaseline {:?}\nbrief {}\n",
            self.plan.baseline,
            self.brief.hex()
        );
        for l in &self.plan.lines {
            let _ = writeln!(t, "line {l:?}");
        }
        for (c, k) in &self.plan.picks {
            let _ = writeln!(t, "pick {} {}", c.0, k.0);
        }
        for d in &self.plan.diffs {
            let _ = writeln!(t, "diff {}", d.0);
        }
        for (p, h) in &self.files {
            let _ = writeln!(t, "file {p:?} {}", h.hex());
        }
        for (f, id) in &self.full {
            let _ = writeln!(t, "list {f:?} {id:?}");
        }
        for (f, id) in &self.pre_existing {
            let _ = writeln!(t, "pre {f:?} {id:?}");
        }
        for e in &self.evidence {
            let _ = writeln!(t, "evidence {} {:?} {:?}", e.claim.0, e.file, e.id);
        }
        Sha256::of(t.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survey::{lines as intent_lines, Line};

    const A: &str = "tests/frozen/a.rs";
    const B: &str = "tests/frozen/b.rs";

    fn brief() -> Vec<Line> {
        intent_lines("always:\n  - keeps every copy\nnever:\n  - follows links\n")
            .unwrap()
            .lines
    }

    fn frozen(p: &str) -> bool {
        p.starts_with("tests/frozen/")
    }

    fn claim(id: u64, sort: Sort, cand: u64, diffs: Vec<Diff>) -> Claim {
        Claim {
            id: MsgId(id),
            sort,
            standing: Standing::Accepted,
            candidate: Some(Cand {
                id: ArtId(cand),
                base: "b0".to_owned(),
                diffs,
            }),
        }
    }

    fn diff(id: u64, owner: u64, path: &str) -> Diff {
        Diff {
            id: ArtId(id),
            owner: ArtId(owner),
            paths: vec![path.to_owned()],
        }
    }

    /// Two line claims; candidate 21 also lists 20's diff.
    fn board() -> Vec<Claim> {
        let l = brief();
        vec![
            claim(
                11,
                Sort::Line(l[1].hash()),
                21,
                vec![diff(30, 20, A), diff(31, 21, B)],
            ),
            claim(10, Sort::Line(l[0].hash()), 20, vec![diff(30, 20, A)]),
        ]
    }

    fn got() -> Listings {
        Listings {
            changed: vec![A.to_owned(), B.to_owned()],
            seal: BTreeMap::from([
                (A.to_owned(), vec!["a::copies".to_owned()]),
                (B.to_owned(), vec!["b::links".to_owned()]),
            ]),
            base: BTreeMap::new(),
            whole: vec!["b::links".to_owned(), "a::copies".to_owned()],
            files: vec![
                (A.to_owned(), Sha256::of(b"a")),
                (B.to_owned(), Sha256::of(b"b")),
            ],
        }
    }

    fn seal(claims: &[Claim], got: Listings) -> Result<Seal, Failures> {
        let p = plan(&brief(), claims, &frozen)?;
        collect(p, Sha256::of(b"brief"), got)
    }

    #[test]
    fn the_plan_orders_claims_and_applies_each_diff_once() {
        let p = plan(&brief(), &board(), &frozen).unwrap();
        assert_eq!(p.baseline, "b0");
        assert_eq!(p.picks, [(MsgId(10), ArtId(20)), (MsgId(11), ArtId(21))]);
        assert_eq!(p.diffs, [ArtId(30), ArtId(31)]);
        assert!(p.uncovered.is_empty());
    }

    #[test]
    fn coverage_refusals_are_all_named() {
        let l = brief();
        let mut c = board();
        c.remove(0);
        c[0].standing = Standing::Unsettled("OPEN".to_owned());
        c.push(Claim {
            id: MsgId(12),
            sort: Sort::Base,
            standing: Standing::Unsettled("ESCALATED".to_owned()),
            candidate: None,
        });
        let e = plan(&l, &c, &frozen).unwrap_err();
        assert!(
            e.contains(&"claim 10 is OPEN, not settled".to_owned()),
            "{e:?}"
        );
        assert!(
            e.contains(&"claim 12 is ESCALATED, not settled".to_owned()),
            "{e:?}"
        );
        assert!(
            e.contains(&"line \"follows links\" has no survey claim".to_owned()),
            "{e:?}"
        );
    }

    #[test]
    fn a_line_nano_dropped_is_uncovered_and_an_agent_drop_blocks() {
        let mut c = board();
        c[0].standing = Standing::Dropped { by_nano: true };
        let p = plan(&brief(), &c, &frozen).unwrap();
        assert_eq!(p.uncovered, ["follows links"]);
        c[0].standing = Standing::Dropped { by_nano: false };
        let e = plan(&brief(), &c, &frozen).unwrap_err();
        assert_eq!(e, ["claim 11 was dropped by an agent; Nano must decide it"]);
    }

    #[test]
    fn a_base_claim_dropped_by_anyone_is_settled() {
        let mut c = board();
        c.push(Claim {
            id: MsgId(13),
            sort: Sort::Base,
            standing: Standing::Dropped { by_nano: false },
            candidate: None,
        });
        assert!(plan(&brief(), &c, &frozen).is_ok());
    }

    #[test]
    fn the_manifest_refuses_bases_paths_and_missing_candidates() {
        let mut c = board();
        c[0].candidate.as_mut().unwrap().base = "b1".to_owned();
        c[1].candidate
            .as_mut()
            .unwrap()
            .diffs
            .push(diff(32, 20, "src/lib.rs"));
        let e = plan(&brief(), &c, &frozen).unwrap_err();
        assert!(
            e.contains(&"accepted candidates differ in base: b0, b1".to_owned()),
            "{e:?}"
        );
        assert!(
            e.contains(&"candidate 20 diff 32 touches unprotected \"src/lib.rs\"".to_owned()),
            "{e:?}"
        );
        c[0].candidate = None;
        let e = plan(&brief(), &c, &frozen).unwrap_err();
        assert!(
            e.contains(&"accepted claim 11 has no current candidate".to_owned()),
            "{e:?}"
        );
        assert_eq!(
            plan(&[], &[], &frozen).unwrap_err(),
            ["no accepted candidate to seal"]
        );
    }

    #[test]
    fn listings_refuse_blank_duplicate_and_empty_output() {
        assert_eq!(listing("a\nb\r\n").unwrap(), ["a", "b"]);
        assert_eq!(listing("").unwrap_err(), "listing is empty");
        assert_eq!(listing("a\n\nb").unwrap_err(), "listing has a blank line");
        assert_eq!(listing("a\na\n").unwrap_err(), "listing prints \"a\" twice");
    }

    #[test]
    fn collection_binds_by_own_diffs_and_digests_stably() {
        let s = seal(&board(), got()).unwrap();
        assert_eq!(
            s.evidence,
            [
                Evidence {
                    claim: MsgId(10),
                    file: A.to_owned(),
                    id: "a::copies".to_owned()
                },
                Evidence {
                    claim: MsgId(11),
                    file: B.to_owned(),
                    id: "b::links".to_owned()
                },
            ]
        );
        assert_eq!(s.full.len(), 2);
        assert_eq!(s.digest(), seal(&board(), got()).unwrap().digest());
        let mut other = got();
        other.files[0].1 = Sha256::of(b"changed");
        assert_ne!(s.digest(), seal(&board(), other).unwrap().digest());
    }

    #[test]
    fn the_digest_ignores_file_order_and_refuses_a_doubled_path() {
        let mut flipped = got();
        flipped.files.reverse();
        assert_eq!(
            seal(&board(), got()).unwrap().digest(),
            seal(&board(), flipped).unwrap().digest()
        );
        let mut doubled = got();
        doubled.files.push((A.to_owned(), Sha256::of(b"other")));
        let e = seal(&board(), doubled).unwrap_err();
        assert_eq!(e, ["protected file \"tests/frozen/a.rs\" is listed twice"]);
    }

    #[test]
    fn the_sealed_lines_are_the_checked_ones() {
        let s = seal(&board(), got()).unwrap();
        assert_eq!(
            s.plan.lines,
            ["always/keeps every copy", "never/follows links"]
        );
    }

    #[test]
    fn ids_kept_from_the_baseline_are_not_new() {
        let mut g = got();
        g.base.insert(A.to_owned(), vec!["a::copies".to_owned()]);
        let e = seal(&board(), g).unwrap_err();
        assert_eq!(e, ["accepted claim 10 has no new test id"]);
    }

    #[test]
    fn baseline_tests_are_pre_existing_not_orphans() {
        let mut g = got();
        g.seal.get_mut(A).unwrap().push("a::old".to_owned());
        g.whole.push("a::old".to_owned());
        g.base.insert(A.to_owned(), vec!["a::old".to_owned()]);
        let s = seal(&board(), g).unwrap();
        assert_eq!(s.pre_existing, [(A.to_owned(), "a::old".to_owned())]);
        assert!(s.evidence.iter().all(|e| e.id != "a::old"));
        assert_ne!(s.digest(), seal(&board(), got()).unwrap().digest());
    }

    #[test]
    fn a_pre_existing_test_that_disappears_fails_closed() {
        let mut g = got();
        g.base.insert(A.to_owned(), vec!["a::old".to_owned()]);
        let e = seal(&board(), g).unwrap_err();
        assert_eq!(
            e,
            ["pre-existing test \"a::old\" in \"tests/frozen/a.rs\" is no longer listed"]
        );
    }

    #[test]
    fn collection_refuses_unbound_doubled_and_unowned_ids() {
        let mut g = got();
        g.whole.push("ghost".to_owned());
        g.seal.get_mut(B).unwrap().push("a::copies".to_owned());
        g.changed.push("tests/frozen/c.rs".to_owned());
        let e = seal(&board(), g).unwrap_err();
        for want in [
            "test \"ghost\" has no file binding",
            "test \"a::copies\" is listed under \"tests/frozen/a.rs\" and \"tests/frozen/b.rs\"",
            "changed file \"tests/frozen/c.rs\" is in no candidate's own diffs",
        ] {
            assert!(e.contains(&want.to_owned()), "{want:?} not in {e:?}");
        }
        let mut g = got();
        g.whole.pop();
        let e = seal(&board(), g).unwrap_err();
        assert_eq!(e, ["test \"a::copies\" is missing from the whole listing"]);
    }

    #[test]
    fn a_file_in_two_candidates_own_diffs_is_refused() {
        let mut c = board();
        c[0].candidate.as_mut().unwrap().diffs.push(diff(33, 21, A));
        let e = seal(&c, got()).unwrap_err();
        assert!(
            e.contains(
                &"changed file \"tests/frozen/a.rs\" is in the own diffs of 2 candidates"
                    .to_owned()
            ),
            "{e:?}"
        );
    }

    #[test]
    fn a_claim_for_a_removed_line_proves_nothing() {
        let mut c = board();
        c[0].sort = Sort::Line(Sha256::of(b"gone").hex());
        c.push(claim(
            12,
            Sort::Line(brief()[1].hash()),
            22,
            vec![diff(34, 22, "tests/frozen/c.rs")],
        ));
        let mut g = got();
        g.changed.push("tests/frozen/c.rs".to_owned());
        g.seal
            .insert("tests/frozen/c.rs".to_owned(), vec!["c::links".to_owned()]);
        g.whole.push("c::links".to_owned());
        let e = seal(&c, g).unwrap_err();
        assert_eq!(e, ["orphan test \"b::links\" in \"tests/frozen/b.rs\""]);
    }
}
