//! `bbp`: host commands for the Blackboard Protocol.
//!
//! ```text
//! bbp mcp                                   per-turn MCP server; env BBP_DIR, BBP_TASK, BBP_PRINCIPAL, BBP_TURN or BBP_SESSION=yes (with BBP_MCP_RELAY: relay to the broker)
//! bbp mcp-broker --pipes DIR --harness PID  serves a confined harness's relay; env as bbp mcp
//! bbp open    --dir D --task T --repo R --brief FILE --roster FILE [--human ID] [--profiles FILE] [--live-turns N] [--policy turn-based|event-driven] [--gates scratch|owned]
//!                                          --gates scratch (#447): human gates take an --as answer; refused unless R is on the scratch list. Owned (default): approve-plan/approve-merge need --approval
//! bbp gates   --dir D scratch-add --repo R --source REF [--as WHO] | scratch-list   D195: the repos whose tasks may open --gates scratch; REF names where Nano approved it
//! bbp open    --mode claims --dir D --task T --repo R --brief FILE --roster FILE --profiles FILE [--claims FILE] [--human ID] [--confine sandbox|none]
//!                                          claims mode: the profile set names test_paths and an erosion profile or "erosion":"off"; a host that cannot sandbox refuses (bad_claims_config)
//!                                          [--base REF --repo-path PATH --work DIR] brownfield (#598): runs the suite on REF sandboxed first; red refuses (baseline_red), green pins REF as the baseline
//!                                          [--baseline-skip P1,P2*] with --base (#1456): leave these profiles (a trailing * is a name prefix) out of the base run; each must run only protected test paths; the baseline report lists them
//!                                          [--holdout-profiles FILE --holdout-root DIR] freezes a holdout suite (#597): holdout:/golden: profiles over the files under DIR
//!                                          [--golden DIR] adds a signed golden set (MANIFEST + SIGNOFF, else bad_golden) as a golden: profile; inside the holdout root, or alone as the whole suite
//! bbp holdout --dir D --task T --holdout-profiles FILE --holdout-root DIR [--golden DIR]   adopt a new holdout suite version: pure additions are written as holdout_extended, anything else needs `bbp human holdout-updated DIGEST`
//! bbp pause   --dir D --task T --reason spend_ceiling|call_ceiling|breaker --op OP [--detail TEXT]   #598: the host pauses an open claims task (task_paused); prints the response JSON, a refusal included; the same OP replays
//! bbp finding --dir D --task T --claim N --op OP --text TEXT [--refs art:N,msg:N]   #1382 C-R13: a non-scoring host note replying to claim N; prints the response JSON, a refusal included; the same OP replays
//! bbp takeover-input --dir D --task T --takeover N --seq S --sha256 HEX   D104: one batch of takeover input, the raw bytes on stdin, at most 4096; HEX chains it to the last batch
//! bbp takeover-ended --dir D --task T --takeover N --reason released|expired|revoked|turn-ended|mux-lost   D104: orch ends a takeover (`released` only after `bbp human takeover-release N`)
//! bbp golden-run DIR                        the golden: profile's case runner: checks the sign-off, runs each case in the current directory, prints verdicts only
//! bbp inbox   --dir D --task T[,T2...] [--json yes]   open escalations of claims tasks as JSON: irreversible first, then by task as given, oldest first within a task
//! bbp claims  --dir D --task T [--json yes]   every claim of a claims task as a JSON array of claim views, in id order (read-only: it reads a private copy of the log, so a torn tail is left as is; the LEL tab's map, via Mill Board `lel_claims`); an unknown or non-claims task is an error
//! bbp decision --dir D --task T --decision ID[,ID2...]   was each decision id (`bbp human --decision`) applied, and at which rev: `[{"decision":ID,"applied":bool,"rev":N|null}]`, read from the log
//! bbp assign  --dir D --task T --role ROLE --principal ID --vendor V
//! bbp card    --dir D --task T
//! bbp tick    --dir D --task T
//! bbp human   --dir D --task T [--rev N] [--as WHO] [--fence N] [--decision ID (needs --fence)] [--approval FILE] [--dry-run yes] VERB ARGS...
//!                                          --approval FILE: the board-signed receipt an owned task's approve-plan/approve-merge needs, fenced on its revision; the answer is labelled by its approver. --op may not start with by:  approve-plan | approve-merge | reject | decision | ask | answer | rerun | receipt | resume | extend | cancel
//!                                          claims mode: claim MSG accept|drop|reopen | choose Q C | extend-claim MSG | withdraw-rerun ART | action-result MARK done|aborted | refine MSG|task BRIEF TEXT | close | holdout-updated DIGEST | takeover MSG SESSION CLIENT MINUTES REASON | takeover-release N
//!                                          | intent FILE [claims=msg:1,msg:2] [domains=a,b] (#598: new brief; no list = every claim)
//!                                          reject, rerun, resume, cancel and close need --rev, the card revision you saw; --dry-run prints the events without committing
//! bbp runner  --dir D --task T --repo-path PATH --work DIR [--confine sandbox|none]
//! bbp mod-health --dir D --task T [--check yes | --reset yes --rev N]  replayed launch-loop health
//! bbp quiesce --dir D --task T             for an ended task: `true` once no moderator, runner, harness group or session cgroup of it runs; kills groups a dead moderator left and populated cgroups
//! bbp profiles rust-lld --sysroot PATH     pre-task, bounded Rust/LLD test profile
//! bbp metrics --dir D --task T                             concurrency metrics of the task's log, as JSON
//! bbp agents-check --control FILE --treatment FILE --criteria FILE   every role pins a priced model, identically across arms; run before the run
//! bbp pairs   --manifest FILE                              the 2b gate criteria over a run's pairs, as JSON
//! bbp why     --dir D (--task T | T) [--turn N]            why each turn was granted (wake reason, or Explicit), replayed from the log, as JSON
//! bbp canary  --dir D --task T --repo-path P --work W --ref REF --profile NAME [--budget-secs N]   one frozen profile re-run on REF in the sandbox, as a report (JSON); writes nothing to the task (#599, D217)
//! bbp why     --dir D (--task T | T) --claim ID [--at REV] how one claim moved: each evidence and status change with the rule that fired, replayed from the log, as JSON
//! bbp verify  --dir D --task T [--expect H]               check the log's hash chain without changing it; prints lines, unchained, head; H must be the hash of one of its lines
//! bbp grade   pack --manifest M --rubrics D --seed S --out O | release --key K --held H --scores S --out O | join --key K --scores S --unused-scores U --release R --rubrics D   blind rubric grading
//! bbp tokens  --dir D --task T [--criteria FILE] [--api-usage FILE]   model tokens per turn, from the harness output, as JSON; weighted by the criteria file; a mismatch with the API usage is an error
//! bbp dry-run --name N --data NAME=PATH[,NAME=PATH...] --work DIR [--wall-secs N] -- PROGRAM ARGS...
//!                                          #598: run PROGRAM confined (no endpoints), reading only the real_data roots, writing only its plan ($BBP_PLAN);
//!                                          prints the plan's path, digest and entry count, never the plan
//! bbp profile-set --dir D --task T                        the frozen profile set, digest checked: baseline, protected, test_paths, profile names and args; never env values
//! bbp shadow  --dir D --task T                             how often an event-driven rule would have picked another role, as JSON
//! bbp mod     --dir D --task T --repo-path PATH --work DIR --agents FILE [--confine sandbox|none] [--poll-ms N] [--max-wall-secs N] [--end-grace-secs N] [--deadline-unix SECS] [--max-usd C --criteria FILE] [--slots DIR --agent-slots N --validator-slots N [--claim FILE]]
//! bbp slot-hold                           holds the slot lock on stdout until stdin closes and no other process is in the group it leads; started by bbp mod
//! bbp slot-hold --cgroup PATH [--deadline-ms N]   D104: holds the slot lock on stdout until stdin closes and the cgroup is empty; at the deadline writes cgroup.kill
//! bbp slot-hold --cgroup PATH --slots DIR [--deadline-ms N]   D108: takes a free agent slot from DIR itself and prints the descriptor it holds it on as stdout's first line; exits non-zero, taking nothing, when every agent slot is held
//! bbp cgroup-scope --dir D                 D104: the cgroup name this control directory's sessions must sit below
//! bbp cgroup-open --dir D --task T --cgroup PATH   D104: records a mux-hosted session's cgroup for the task, then creates it (refused if it exists or isn't below the scope)
//! bbp __sandbox ...                         the sandbox helper rusty_sandbox re-invokes; not for hands
//! ```

use rusty_bbp::*;
use rusty_bbp_host::{
    admin, admission, args::Args, baseline, broker, canary, decision, dry_run, golden, grade,
    holdout, human, inbox, mcp, moderator, pairs, pins, profiles, report, response_json, runner,
    shadow, slots, tokens, verify, why,
};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

/// `--holdout-profiles FILE --holdout-root DIR`, both or neither, and an
/// optional signed `--golden DIR`. The inner `Err` is a refusal the CLI
/// prints like any other response: an unsigned golden set (`bad_golden`).
type Loaded = Result<Option<holdout::HoldoutSet>, Rejection>;

fn holdout_set(a: &Args) -> Result<Loaded, String> {
    let base = match (a.flags.get("holdout-profiles"), a.flags.get("holdout-root")) {
        (None, None) => None,
        (Some(p), Some(root)) => {
            let set = profiles::read_file(&PathBuf::from(p))?;
            Some(holdout::HoldoutSet::scan(set, &PathBuf::from(root))?)
        }
        _ => return Err("--holdout-profiles and --holdout-root go together".into()),
    };
    let Some(g) = a.flags.get("golden") else {
        return Ok(Ok(base));
    };
    let g = PathBuf::from(g);
    if let Err(why) = golden::check_signed(&g) {
        return Ok(Err(Rejection::new(Code::BadGolden, why)));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    holdout::with_golden(base, &g, &exe).map(|h| Ok(Some(h)))
}

/// Run `f` on the holdout set, or print the refusal that stopped it.
fn with_holdout(
    a: &Args,
    f: impl FnOnce(Option<holdout::HoldoutSet>) -> Result<String, String>,
) -> Result<String, String> {
    match holdout_set(a)? {
        Ok(hs) => f(hs),
        Err(refused) => Ok(response_json(&Response::Rejected(refused))),
    }
}

/// `bbp dry-run FLAGS -- PROGRAM ARGS...`, always sandboxed.
fn dry_run(argv: &[String]) -> Result<String, String> {
    let split = argv
        .iter()
        .position(|x| x == "--")
        .ok_or("usage: bbp dry-run --name N --data NAME=PATH,... --work DIR -- PROGRAM ARGS...")?;
    let a = Args::parse(argv[..split].iter().cloned());
    let (program, args) = argv[split + 1..]
        .split_first()
        .ok_or("bbp dry-run: no program after --")?;
    let data = a
        .flag("data")?
        .split(',')
        .map(|kv| {
            kv.split_once('=')
                .map(|(k, v)| (k.to_owned(), PathBuf::from(v)))
                .ok_or_else(|| format!("--data {kv}: NAME=PATH required"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let wall = a
        .flags
        .get("wall-secs")
        .map(|s| {
            s.parse::<u64>()
                .map_err(|_| "--wall-secs: a number".to_owned())
        })
        .transpose()?
        .unwrap_or(3600);
    let req = dry_run::Request {
        name: a.flag("name")?.to_owned(),
        data,
        work: PathBuf::from(a.flag("work")?),
        program: program.clone(),
        args: args.to_vec(),
        wall: std::time::Duration::from_secs(wall),
    };
    runner::probe_host().map_err(|e| format!("bbp dry-run needs a sandbox: {e}"))?;
    let state = dry_run::state_dir(&req.work)?;
    let summary = dry_run::run(&runner::sandboxed(&state)?, &req)?;
    rusty_serde::json::to_string(&summary).map_err(|e| e.to_string())
}

fn run() -> Result<String, String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let sub = argv.first().cloned().ok_or(
        "usage: bbp <mcp|open|assign|card|tick|human|erosion|runner|metrics|tokens|pairs|agents-check|grade|why|verify|shadow|profile-set|canary|mod> ...",
    )?;
    if sub == "__sandbox" {
        let rest: Vec<OsString> = std::env::args_os().skip(2).collect();
        let err = rusty_sandbox::run_helper(&rest);
        eprintln!("bbp __sandbox: {err}");
        std::process::exit(i32::from(rusty_sandbox::SETUP_FAILED));
    }
    if sub == "dry-run" {
        return dry_run(&argv[1..]);
    }
    let a = Args::parse(argv.into_iter().skip(1));
    if sub == "slot-hold" {
        let deadline = a
            .flags
            .get("deadline-ms")
            .map(|ms| {
                ms.parse::<u64>()
                    .map_err(|_| "--deadline-ms must be a number")
            })
            .transpose()?
            .map(|ms| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms));
        if let Some(cgroup) = a.flags.get("cgroup") {
            let slots = a.flags.get("slots").map(PathBuf::from);
            return cgroup_hold(cgroup, slots.as_deref(), deadline);
        }
        if a.flags.contains_key("slots") {
            return Err("--slots needs --cgroup".into());
        }
        slots::hold_while_alive(deadline);
        return Ok(String::new());
    }
    if sub == "profiles" {
        if a.pos(0)? != "rust-lld" {
            return Err("usage: bbp profiles rust-lld --sysroot PATH".into());
        }
        return profiles::ProfileSet::rust_lld_tests(&PathBuf::from(a.flag("sysroot")?))?
            .to_bytes()
            .and_then(|bytes| String::from_utf8(bytes).map_err(|e| e.to_string()));
    }
    if sub == "grade" {
        let p = |k: &str| a.flag(k).map(PathBuf::from);
        return match a.pos(0)? {
            "pack" => {
                grade::write_pack(&p("manifest")?, &p("rubrics")?, a.flag("seed")?, &p("out")?)
            }
            "release" => grade::release_files(&p("key")?, &p("held")?, &p("scores")?, &p("out")?),
            "join" => grade::join_files(
                &p("key")?,
                &p("scores")?,
                &p("unused-scores")?,
                &p("release")?,
                &p("rubrics")?,
            ),
            other => Err(format!("unknown grade action {other} (pack|release|join)")),
        };
    }
    if sub == "agents-check" {
        let read = |k: &str| moderator::Launchers::read_file(&PathBuf::from(a.flag(k)?));
        let (c, _) = tokens::read_criteria(&PathBuf::from(a.flag("criteria")?))?;
        let control =
            pins::check_run(&read("control")?, &c).map_err(|e| format!("control: {e}"))?;
        let treatment =
            pins::check_run(&read("treatment")?, &c).map_err(|e| format!("treatment: {e}"))?;
        pins::check_arms(&control, &treatment)?;
        let json = |m: &std::collections::BTreeMap<String, String>| {
            rusty_serde::json::to_string(m).map_err(|e| e.to_string())
        };
        return Ok(format!(
            "{{\"control\":{},\"treatment\":{}}}",
            json(&control)?,
            json(&treatment)?
        ));
    }
    if sub == "golden-run" {
        // The `golden:` profile's command, inside the sandbox, in the
        // candidate's tree: verdicts only, never case output.
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        let (report, all) = golden::run_all(&PathBuf::from(a.pos(0)?), &cwd)?;
        return if all { Ok(report) } else { Err(report) };
    }
    if sub == "pairs" {
        return pairs::json(&PathBuf::from(a.flag("manifest")?));
    }
    if sub == "mcp" {
        // Catalogue first: it refuses any binding, the relay var included.
        if mcp::catalogue::from_env()? {
            let stdin = std::io::stdin();
            return mcp::catalogue::serve(stdin.lock(), std::io::stdout().lock())
                .map(|()| String::new())
                .map_err(|e| e.to_string());
        }
        // Inside a harness sandbox: relay to the broker instead of serving.
        if let Some(pipes) = std::env::var_os(broker::RELAY_ENV) {
            return broker::relay(&PathBuf::from(pipes)).map(|()| String::new());
        }
        let binding = mcp::Binding::from_env()?;
        return mcp::Server::new(binding)?
            .serve()
            .map(|_| String::new())
            .map_err(|e| e.to_string());
    }
    if sub == "mcp-broker" {
        let harness = a
            .flag("harness")?
            .parse()
            .map_err(|_| "--harness must be a pid")?;
        let pipes = PathBuf::from(a.flag("pipes")?);
        return broker::broker(&pipes, mcp::Binding::from_env()?, harness).map(|()| String::new());
    }
    let dir = PathBuf::from(a.flag_or_env("dir", "BBP_DIR")?);
    if sub == "cgroup-scope" {
        return cgroup_scope(&dir);
    }
    if sub == "erosion" {
        return erosion(&a, &dir);
    }
    if sub == "gates" {
        return gates(&a, &dir);
    }
    // `bbp why TASK` names the task positionally too.
    let task = match (sub.as_str(), a.positional.first()) {
        ("why", Some(t)) => TaskId(t.clone()),
        _ => TaskId(a.flag_or_env("task", "BBP_TASK")?),
    };
    if sub == "inbox" {
        let mut tasks: Vec<TaskId> = task.0.split(',').map(|t| TaskId(t.to_owned())).collect();
        tasks.extend(a.positional.iter().map(|t| TaskId(t.clone())));
        return inbox::json(&dir, &tasks);
    }
    if sub == "claims" {
        return inbox::claims_json(&dir, &task);
    }
    if sub == "decision" {
        return decision::json(&dir, &task, a.flag("decision")?);
    }
    if sub == "cgroup-open" {
        return cgroup_open(&dir, &task, &PathBuf::from(a.flag("cgroup")?));
    }
    if sub == "quiesce" {
        return moderator::quiesce(&dir, &task).map(|quiet| quiet.to_string());
    }
    if sub == "mod-health" {
        if a.flags.get("reset").is_some_and(|value| value == "yes") {
            let rev = a
                .flag("rev")?
                .parse()
                .map_err(|_| "--rev must be a number")?;
            moderator::reset_failures(&dir, &task, Rev(rev))?;
        }
        let health = rusty_bbp_host::moderator_health::read(&dir, &task)?;
        if a.flags.get("check").is_some_and(|value| value == "yes") {
            health.check()?;
        }
        return rusty_serde::json::to_string(&health).map_err(|e| e.to_string());
    }
    let resp = match sub.as_str() {
        "open" => {
            let brief = std::fs::read(a.flag("brief")?).map_err(|e| e.to_string())?;
            let human = PrincipalId(
                a.flags
                    .get("human")
                    .cloned()
                    .unwrap_or_else(|| "human".into()),
            );
            let set = match a.flags.get("profiles") {
                Some(file) => profiles::read_file(&PathBuf::from(file))?,
                None => profiles::ProfileSet::shell("test", "cargo test"),
            };
            let roster = admin::read_roster(&PathBuf::from(a.flag("roster")?))?;
            if a.flags.get("mode").is_some_and(|m| m == "claims") {
                if a.flags.contains_key("gates") {
                    return Err("--gates: claims mode has no scratch gates yet (D190)".into());
                }
                let cfg = match a.flags.get("claims") {
                    Some(file) => admin::read_claims_config(&PathBuf::from(file))?,
                    None => ClaimsConfig::default(),
                };
                let confine = a.flags.get("confine").map(String::as_str);
                let probe = || match confine {
                    None | Some("sandbox") => runner::probe_host(),
                    Some(other) => Err(format!("--confine {other}")),
                };
                if a.flags.contains_key("baseline-skip") && !a.flags.contains_key("base") {
                    return Err("--baseline-skip needs --base".into());
                }
                return with_holdout(&a, |holdout| {
                    // #598: `--base REF --repo-path PATH --work DIR` runs the
                    // build suite on REF, sandboxed, before anything is
                    // written, and only once the holdout is known isolated.
                    let baseline = match a.flags.get("base") {
                        None => None,
                        Some(r) => {
                            probe()?;
                            let repo = PathBuf::from(a.flag("repo-path")?);
                            let work = PathBuf::from(a.flag("work")?);
                            let base = baseline::resolve(&repo, r)?;
                            let (run, skipped) = match a.flags.get("baseline-skip") {
                                Some(p) => baseline::skip(&set, p)?,
                                None => (set.clone(), vec![]),
                            };
                            let exec = runner::sandboxed(&dir.join("sandbox-state"))?;
                            let checked = runner::isolated_baseline(
                                &exec,
                                &run,
                                holdout.as_ref(),
                                &repo,
                                &work,
                                &base,
                            );
                            match checked {
                                Ok(b) => Some(baseline::Baseline { skipped, ..b }),
                                Err(refused) => {
                                    return Ok(response_json(&Response::Rejected(refused)))
                                }
                            }
                        }
                    };
                    admin::open_claims_task(
                        &dir,
                        &task,
                        a.flag("repo")?,
                        &brief,
                        &human,
                        &set,
                        holdout.as_ref(),
                        roster,
                        cfg,
                        baseline.as_ref(),
                        probe,
                    )
                    .map(|r| response_json(&r))
                });
            }
            let live = match a.flags.get("live-turns") {
                Some(v) => v.parse().map_err(|_| "--live-turns must be a number")?,
                None => 1,
            };
            let policy = match a.flags.get("policy") {
                Some(v) => admin::parse_policy(v)?,
                None => admin::default_policy(live),
            };
            admin::open_task_gated(
                &dir,
                &task,
                a.flag("repo")?,
                &brief,
                &human,
                &set,
                roster,
                (live, policy),
                open_gates(&a)?,
            )?
        }
        "pause" => admin::pause(
            &dir,
            &task,
            admin::pause_reason(a.flag("reason")?)?,
            a.flags.get("detail").map_or("", String::as_str),
            OpId(a.flag("op")?.to_owned()),
        )?,
        "finding" => admin::finding(
            &dir,
            &task,
            MsgId(
                a.flag("claim")?
                    .parse()
                    .map_err(|_| "--claim must be a message number")?,
            ),
            a.flag("text")?,
            a.flags.get("refs").map_or(Ok(vec![]), |v| {
                v.split(',').map(rusty_bbp_host::mcp::parse_ref).collect()
            })?,
            OpId(a.flag("op")?.to_owned()),
        )?,
        // D104: orch records takeover input (text on stdin) and ends takeovers.
        "takeover-input" => {
            let bytes = takeover_batch(std::io::stdin().lock())?;
            let num = |k: &str| -> Result<u64, String> {
                a.flag(k)?
                    .parse()
                    .map_err(|_| format!("--{k} must be a number"))
            };
            admin::takeover_input(
                &dir,
                &task,
                human::takeover_id(a.flag("takeover")?)?,
                num("seq")?,
                bytes,
                Sha256::from_hex(a.flag("sha256")?).ok_or("--sha256 must be 64 hex digits")?,
            )?
        }
        "takeover-ended" => admin::takeover_ended(
            &dir,
            &task,
            human::takeover_id(a.flag("takeover")?)?,
            admin::parse_takeover_end(a.flag("reason")?)?,
        )?,
        "holdout" => {
            return with_holdout(&a, |next| {
                let next =
                    next.ok_or("--holdout-profiles and --holdout-root, or --golden, are required")?;
                admin::adopt_holdout(&dir, &task, &next).map(|r| response_json(&r))
            });
        }
        "mod" => {
            let confinement = match a.flags.get("confine").map(String::as_str) {
                Some("none") => runner::Confinement::Unconfined,
                None | Some("sandbox") => runner::Confinement::Sandboxed,
                Some(other) => return Err(format!("unknown confinement {other}")),
            };
            let num = |k: &str, d: u64| -> Result<u64, String> {
                match a.flags.get(k) {
                    Some(v) => v.parse().map_err(|_| format!("--{k} must be a number")),
                    None => Ok(d),
                }
            };
            let cfg = moderator::Config {
                dir: dir.clone(),
                task: task.clone(),
                bbp: std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?,
                repo: PathBuf::from(a.flag("repo-path")?),
                work: PathBuf::from(a.flag("work")?),
                launchers: moderator::Launchers::read_file(&PathBuf::from(a.flag("agents")?))?,
                confinement,
                poll: std::time::Duration::from_millis(num("poll-ms", 500)?),
                max_wall: std::time::Duration::from_secs(num("max-wall-secs", u64::MAX / 1000)?),
                end_grace: std::time::Duration::from_secs(num("end-grace-secs", 60)?),
                deadline: a
                    .flags
                    .get("deadline-unix")
                    .map(|_| num("deadline-unix", 0))
                    .transpose()?
                    .map(|s| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s)),
                cost_cap: match (a.flags.get("max-usd"), a.flags.get("criteria")) {
                    (Some(usd), Some(file)) => Some(moderator::CostCap {
                        usd: usd
                            .parse()
                            .ok()
                            .filter(|u: &f64| u.is_finite() && *u > 0.0)
                            .ok_or("--max-usd must be a positive number")?,
                        criteria: tokens::read_criteria(&PathBuf::from(file))?.0,
                        criteria_sha256: tokens::read_criteria(&PathBuf::from(file))?.1,
                    }),
                    (None, None) => None,
                    _ => return Err("--max-usd and --criteria go together".into()),
                },
                admission: match a.flags.get("slots") {
                    None if a.flags.contains_key("claim") => {
                        return Err("--claim needs --slots".into())
                    }
                    None => None,
                    Some(slot_dir) => {
                        let count = |k: &str| -> Result<u32, String> {
                            a.flag(k)?
                                .parse()
                                .map_err(|_| format!("--{k} must be a number"))
                        };
                        let capacity = slots::Capacity {
                            agents: count("agent-slots")?,
                            validators: count("validator-slots")?,
                        };
                        let claim = match a.flags.get("claim") {
                            Some(file) => admission::Claim::read_file(&PathBuf::from(file))?,
                            None => admission::Claim::default(),
                        };
                        let slots = slots::Slots::open(&PathBuf::from(slot_dir), capacity)?;
                        Some(admission::Admission::new(
                            slots,
                            &dir,
                            task.0.clone(),
                            claim,
                        )?)
                    }
                },
            };
            let out = moderator::run_to_stop(&cfg)?;
            let visits: Vec<String> = out
                .visits
                .iter()
                .map(|(s, d)| format!("[\"{s:?}\",{}]", d.as_millis()))
                .collect();
            // A stopped run still prints what it has, with the reason, so
            // `bbp pairs` can load it as a failed run; the exit is non-zero.
            let stop = match &out.stop {
                None => String::new(),
                Some(s) => format!(
                    ",\"stop\":\"{}\",\"stop_reason\":{}",
                    match s.kind {
                        moderator::StopKind::Cap => "cap",
                        moderator::StopKind::Wall => "wall",
                    },
                    rusty_serde::json::to_string(&s.reason).map_err(|e| e.to_string())?
                ),
            };
            let json = format!(
                "{{\"state\":\"{:?}\",\"turns_launched\":{},\"runs\":{},\"elapsed_ms\":{},\"state_ms\":[{}],\"replay_equals_live\":{},\"bbp_build_sha\":\"{}\"{stop}}}",
                out.state,
                out.turns_launched,
                out.runs,
                out.elapsed.as_millis(),
                visits.join(","),
                out.replay_equals_live,
                rusty_bbp_host::BUILD_SHA
            );
            return match out.stop {
                None => Ok(json),
                Some(s) => {
                    println!("{json}");
                    Err(s.reason)
                }
            };
        }
        "metrics" => return report::json(&dir, &task, a.flags.get("owner").map(String::as_str)),
        "tokens" => {
            let path = |k: &str| a.flags.get(k).map(PathBuf::from);
            return tokens::json(
                &dir,
                &task,
                path("criteria").as_deref(),
                path("api-usage").as_deref(),
            );
        }
        "why" => {
            let num = |k: &str| -> Result<Option<u64>, String> {
                a.flags
                    .get(k)
                    .map(|v| v.trim_start_matches("msg:").parse())
                    .transpose()
                    .map_err(|_| format!("--{k} must be a number"))
            };
            return match (num("claim")?, num("turn")?) {
                (Some(_), Some(_)) => Err("--claim and --turn are exclusive".into()),
                (Some(c), None) => why::claim_json(&dir, &task, MsgId(c), num("at")?.map(Rev)),
                (None, turn) if !a.flags.contains_key("at") => why::json(&dir, &task, turn),
                (None, _) => Err("--at needs --claim".into()),
            };
        }
        "verify" => return verify::json(&dir, &task, a.flags.get("expect").map(String::as_str)),
        "shadow" => return shadow::json(&dir, &task),
        "profile-set" => return profiles::public_json(&dir, &task),
        "canary" => {
            let budget = a
                .flags
                .get("budget-secs")
                .map(|v| v.parse::<u64>())
                .transpose()
                .map_err(|_| "--budget-secs must be a number of seconds")?
                .map(|n| canary::Budget {
                    started: std::time::Instant::now(),
                    total: std::time::Duration::from_secs(n),
                });
            let (repo, work) = (
                PathBuf::from(a.flag("repo-path")?),
                PathBuf::from(a.flag("work")?),
            );
            return canary::json(&canary::Request {
                dir: &dir,
                task: &task,
                repo: &repo,
                work_root: &work,
                reference: a.flag("ref")?,
                profile: a.flag("profile")?,
                budget,
            });
        }
        "runner" => {
            let repo = PathBuf::from(a.flag("repo-path")?);
            let work = PathBuf::from(a.flag("work")?);
            if a.flags.get("supervised").is_some_and(|v| v == "yes") {
                let confinement = match a.flags.get("confine").map(String::as_str) {
                    Some("none") => runner::Confinement::Unconfined,
                    None | Some("sandbox") => runner::Confinement::Sandboxed,
                    Some(other) => return Err(format!("unknown confinement {other}")),
                };
                return rusty_bbp_host::run_control::supervised(
                    &dir,
                    &task,
                    &repo,
                    &work,
                    confinement,
                )
                .map(|response| response_json(&response));
            }
            match a.flags.get("confine").map(String::as_str) {
                Some("none") => runner::run_once(
                    &dir,
                    &task,
                    &repo,
                    &work,
                    &runner::Unconfined,
                    runner::Confinement::Unconfined,
                )?,
                None | Some("sandbox") => {
                    let exec = runner::sandboxed(&dir.join("sandbox-state"))?;
                    runner::run_once(
                        &dir,
                        &task,
                        &repo,
                        &work,
                        &exec,
                        runner::Confinement::Sandboxed,
                    )?
                }
                Some(other) => return Err(format!("unknown confinement {other}")),
            }
        }
        "assign" => admin::assign(
            &dir,
            &task,
            &RoleId::from(a.flag("role")?),
            &PrincipalId(a.flag("principal")?.to_owned()),
            a.flag("vendor")?,
        )?,
        "show" => {
            return rusty_serde::json::to_string(&admin::show(&dir, &task)?)
                .map_err(|e| e.to_string())
        }
        "card" => {
            return rusty_serde::json::to_string(&admin::card_view(&dir, &task)?)
                .map_err(|e| e.to_string())
        }
        "tick" => admin::tick(&dir, &task)?,
        "human" => {
            let verb = a.pos(0)?;
            let rest: Vec<&str> = a.positional.iter().skip(1).map(String::as_str).collect();
            let rev = a
                .flags
                .get("rev")
                .map(|r| {
                    r.parse()
                        .map(Rev)
                        .map_err(|_| "--rev must be a number".to_owned())
                })
                .transpose()?;
            let by = a.flags.get("as").map_or(human::UNLABELLED, String::as_str);
            let op = human::op_for(
                by,
                a.flags.get("op").map(String::as_str),
                a.flags.get("decision").map(String::as_str),
                a.flags.contains_key("fence"),
            )?;
            let approval = receipt(&a)?;
            if a.flags.get("dry-run").is_some_and(|v| v != "no") {
                let preview = human::preview_fenced(
                    &dir,
                    &task,
                    verb,
                    &rest,
                    rev,
                    a.flags.get("as").map_or(human::UNLABELLED, String::as_str),
                    a.flags
                        .get("fence")
                        .map(|r| {
                            r.parse()
                                .map(Rev)
                                .map_err(|_| "--fence must be a revision".to_owned())
                        })
                        .transpose()?,
                    op,
                    approval.as_ref(),
                )?;
                return rusty_serde::json::to_string(&preview).map_err(|e| e.to_string());
            }
            human::perform_fenced(
                &dir,
                &task,
                verb,
                &rest,
                rev,
                a.flags.get("as").map_or(human::UNLABELLED, String::as_str),
                a.flags
                    .get("fence")
                    .map(|r| {
                        r.parse()
                            .map(Rev)
                            .map_err(|_| "--fence must be a revision".to_owned())
                    })
                    .transpose()?,
                op,
                approval.as_ref(),
            )?
        }
        other => return Err(format!("unknown subcommand {other}")),
    };
    Ok(response_json(&resp))
}

/// `bbp human --approval FILE`: the board receipt, verified against the key compiled into
/// `bbp` (D194). It names its own op, so it is exclusive with `--op` and `--decision` (D192).
fn receipt(a: &Args) -> Result<Option<rusty_bbp_host::approval::Verified>, String> {
    use rusty_bbp_host::approval;
    let Some(file) = a.flags.get("approval") else {
        return Ok(None);
    };
    if a.flags.contains_key("op") || a.flags.contains_key("decision") {
        return Err("--approval names its own op: drop --op and --decision".into());
    }
    let bytes = std::fs::read(file).map_err(|e| format!("--approval {file}: {e}"))?;
    approval::verify(&approval::key(approval::BOARD_KEY)?, &bytes).map(Some)
}

fn main() -> ExitCode {
    #[cfg(windows)]
    rusty_worktree::dispatch_windows_supervisor();

    match run() {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("bbp: {e}");
            ExitCode::FAILURE
        }
    }
}

/// D104: one takeover batch from `input`, read whole but never past
/// [`rusty_bbp::MAX_TAKEOVER_BATCH`] + 1 bytes, so an oversized batch is
/// refused without buffering it. The bytes are kept exactly as delivered.
fn takeover_batch(input: impl std::io::Read) -> Result<Vec<u8>, String> {
    let max = rusty_bbp::MAX_TAKEOVER_BATCH;
    let mut bytes = Vec::with_capacity(max + 1);
    std::io::Read::read_to_end(&mut input.take(max as u64 + 1), &mut bytes)
        .map_err(|e| format!("stdin: {e}"))?;
    if bytes.len() > max {
        return Err(format!("takeover input batch is over {max} bytes"));
    }
    Ok(bytes)
}

/// `bbp slot-hold --cgroup PATH [--slots DIR]`: holds until the cgroup is
/// empty; with `--slots` it takes the slot itself (D108 item 2).
#[cfg(target_os = "linux")]
fn cgroup_hold(
    cgroup: &str,
    slots: Option<&std::path::Path>,
    deadline: Option<std::time::SystemTime>,
) -> Result<String, String> {
    use rusty_bbp_host::cgroups::{checked, hold, hold_slot, Session};
    let cgroup = checked(std::path::Path::new(cgroup))?;
    // Read before the cgroup wait, so a bad directory fails at once.
    let slots = slots
        .map(rusty_bbp_host::slots::Slots::recorded)
        .transpose()?;
    // Opened once and held: a cgroup made again at the path is not this one.
    let session = loop {
        match Session::open(&cgroup) {
            Ok(session) => break session,
            Err(e) => eprintln!("bbp slot-hold: {e}; still holding"),
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let mut report = |e: &str| eprintln!("bbp slot-hold: {e}; still holding");
    match slots {
        Some(slots) => hold_slot(
            &session,
            &slots,
            deadline,
            std::io::stdin(),
            &mut std::io::stdout(),
            &mut report,
        )?,
        None => hold(&session, deadline, std::io::stdin(), &mut report),
    }
    Ok(String::new())
}

#[cfg(target_os = "linux")]
fn cgroup_scope(dir: &std::path::Path) -> Result<String, String> {
    rusty_bbp_host::cgroups::scope(dir)
}

#[cfg(target_os = "linux")]
fn cgroup_open(
    dir: &std::path::Path,
    task: &TaskId,
    cgroup: &std::path::Path,
) -> Result<String, String> {
    rusty_bbp_host::cgroups::open(dir, task, cgroup).map(|c| c.display().to_string())
}

#[cfg(not(target_os = "linux"))]
fn cgroup_hold(
    _: &str,
    _: Option<&std::path::Path>,
    _: Option<std::time::SystemTime>,
) -> Result<String, String> {
    Err(CGROUPS_LINUX_ONLY.into())
}

#[cfg(not(target_os = "linux"))]
fn cgroup_scope(_: &std::path::Path) -> Result<String, String> {
    Err(CGROUPS_LINUX_ONLY.into())
}

#[cfg(not(target_os = "linux"))]
fn cgroup_open(_: &std::path::Path, _: &TaskId, _: &std::path::Path) -> Result<String, String> {
    Err(CGROUPS_LINUX_ONLY.into())
}

#[cfg(not(target_os = "linux"))]
const CGROUPS_LINUX_ONLY: &str = "session cgroups are Linux only";

/// `bbp open --gates scratch|owned` (#447): owned, the default, writes nothing.
fn open_gates(a: &Args) -> Result<Option<Gates>, String> {
    match a.flags.get("gates").map(String::as_str) {
        None | Some("owned") => Ok(None),
        Some("scratch") => Ok(Some(Gates::Scratch)),
        Some(other) => Err(format!("unknown --gates {other}: scratch or owned")),
    }
}

/// `bbp gates scratch-add|scratch-list` (D195): list a repo whose tasks may open with scratch
/// gates, naming where Nano approved it, or print the list.
fn gates(a: &Args, dir: &std::path::Path) -> Result<String, String> {
    use rusty_bbp_host::scratch_repos;
    match a.pos(0)? {
        "scratch-list" => {
            rusty_serde::json::to_string(&scratch_repos::list(dir)?).map_err(|e| e.to_string())
        }
        "scratch-add" => {
            let record = scratch_repos::Record::new(
                a.flag("repo")?,
                a.flags.get("as").map_or("human", String::as_str),
                a.flag("source")?,
                rusty_bbp_host::now(),
            );
            rusty_serde::json::to_string(&scratch_repos::add(dir, record)?)
                .map_err(|e| e.to_string())
        }
        other => Err(format!(
            "unknown gates action {other} (scratch-add --repo R --source REF [--as WHO] | scratch-list)"
        )),
    }
}

/// `bbp erosion approve|limits` (D115, D118): record Nano's approved
/// erosion limits, or print the newest record (`null` if none).
fn erosion(a: &Args, dir: &std::path::Path) -> Result<String, String> {
    use rusty_bbp_host::erosion_limits;
    let json = |r: &Option<erosion_limits::Record>| {
        rusty_serde::json::to_string(r).map_err(|e| e.to_string())
    };
    match a.pos(0)? {
        "limits" => json(&erosion_limits::newest(dir)?),
        "approve" => {
            let bp = |k: &str| -> Result<i32, String> {
                a.flag(k)?
                    .parse()
                    .map_err(|_| format!("--{k} must be a whole number of basis points"))
            };
            let record = erosion_limits::record(
                bp("concentration-bp")?,
                bp("duplication-bp")?,
                a.flags.get("as").map_or("human", String::as_str),
                a.flag("source")?,
                rusty_bbp_host::now(),
            );
            json(&Some(erosion_limits::approve(dir, record)?))
        }
        other => Err(format!(
            "unknown erosion action {other} (approve --concentration-bp N --duplication-bp M --source REF [--as WHO] | limits)"
        )),
    }
}
