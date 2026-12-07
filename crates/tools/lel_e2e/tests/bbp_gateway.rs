//! A tool agent joins the board over MCP (Let Em Loose #1417, D60).
//!
//! The real `bbp mcp` claims session (`examples/bbp_mcp.rs`) sits behind the
//! gateway as a `per_session` stdio target. Its launch comes from the
//! verified token alone (D226): `BBP_TASK` from `lel.task`, `BBP_PRINCIPAL`
//! from `lel.lens`, `BBP_CLAIM` from `lel.claim`. The lens policy decides
//! which `bbp_*` tools a lens sees and calls; BBP decides what a post may be.
//! Nothing in either comes from the client.
#![cfg(unix)]

use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentgateway_config::Config;
use orch_token::{AUDIENCE, Claims, PolicyDigest, Scope, SigningKey};
use rusty_bbp::{
    ArtifactKind, ClaimsConfig, MessageKind, OpId, PauseReason, PrincipalId, Response, Role,
    RoleId, TaskId,
};
use rusty_bbp_host::admin;
use rusty_bbp_host::mcp::{Binding, Server};
use rusty_bbp_host::profiles::ProfileSet;
use rusty_mcp_server::json::Value as Args;
use rusty_tokio::sync::CancellationToken;
use serde_json::json;

#[path = "../../../apps/rusty_agent_gateway/crates/agentgateway/tests/common/mod.rs"]
mod common;
use common::mcp;
use common::{free_port, yaml_path};

/// orch-token's test-only key; orch mints the session's token with it.
const PEM: &[u8] =
    include_bytes!("../../../apps/rusty_orch/crates/orch-token/testdata/test-only-p256.pem");
const KID: &str = "bbp-e2e";
const HOST: &str = "e2e-host";
/// What orch puts in `iss` for [`HOST`].
const ISSUER: &str = "lel-orch@e2e-host";
const TASK: &str = "T1417";

/// A critic: reads everything, posts, stores nothing.
const CRITIC: &str = "schema = 1\nlens = \"critic\"\nrole = \"critic\"\n\n[tools]\nallow = [\"bbp_task_card\", \"bbp_read\", \"bbp_get_artifact\", \"bbp_claims_delta\", \"bbp_claim_card\", \"bbp_claim_line\", \"bbp_post\"]\n";

fn key() -> SigningKey {
    SigningKey::from_pem(PEM, KID).expect("test key parses")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock should be after the epoch")
        .as_secs()
}

/// The token orch mints for a critic session on `claim`.
fn token_for(claim: u64) -> String {
    token_at(claim, now())
}

/// A critic token on `claim`, issued at `issued` (Unix seconds), valid 600 s.
fn token_at(claim: u64, issued: u64) -> String {
    let scope = Scope::new(
        "rusty_mill",
        TASK,
        &claim.to_string(),
        "critic",
        orch_token::Role::Critic,
        1,
    )
    .expect("scope");
    let policy: PolicyDigest = orch_token::policy_digest(CRITIC.as_bytes());
    let claims = Claims::new(
        HOST,
        scope,
        policy,
        vec![],
        [7; 16],
        issued,
        Duration::from_secs(600),
    )
    .expect("claims");
    orch_token::mint(&claims, &key()).expect("orch mints")
}

fn fixture() -> String {
    let mut path = std::env::current_exe().expect("test binary should have a path");
    path.pop();
    path.pop();
    path.push("examples");
    path.push("lel_bbp_mcp");
    assert!(path.exists(), "fixture not built at {}", path.display());
    yaml_path(&path)
}

// ------------------------------------------------------------------ board

fn lens(id: &str, order: u16) -> Role {
    use ArtifactKind::*;
    use MessageKind::*;
    Role::new(id, order)
        .post(&[Claim, Evidence])
        .write(&[Diff, Candidate, Source])
        .read_artifacts(&[Brief, Diff, Candidate, TestReport, Log, Source])
}

/// A claims task with lenses `architect` and `critic`, and two claims by
/// `architect`: their message ids.
fn board(dir: &Path, critic: Role) -> (u64, u64) {
    let task = TaskId(TASK.into());
    let mut set = ProfileSet::shell("test", "sh ./test.sh");
    set.test_paths = vec!["tests/**".into()];
    set.erosion = Some("off".into());
    let opened = admin::open_claims_task(
        dir,
        &task,
        "local",
        b"Make the flag say ok.",
        &PrincipalId("human".into()),
        &set,
        None,
        vec![lens("architect", 0), critic],
        ClaimsConfig::default(),
        None,
        || Ok(()),
    )
    .expect("open");
    assert!(matches!(opened, Response::Stored(_)), "{opened:?}");
    for who in ["architect", "critic"] {
        admin::assign(
            dir,
            &task,
            &RoleId::from(who),
            &PrincipalId(who.into()),
            "v",
        )
        .expect("assign");
    }
    let mut architect = Server::new(Binding {
        dir: dir.to_path_buf(),
        task,
        principal: PrincipalId("architect".into()),
        turn: None,
        hidden: vec![],
        view: None,
        claim: None,
    })
    .expect("server");
    let brief = brief(dir);
    let mut post = |text: &str| {
        let req: rusty_serde::Value = rusty_serde::json::from_str(&format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"post","arguments":{{"op":"c-{text}","kind":"claim","text":"{text}","domains":["d"],"stakes":"low","reversible":true,"refs":["art:{brief}"]}}}}}}"#
        ))
        .expect("json");
        let reply = architect.handle(&req).expect("reply");
        let text = reply["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .to_owned();
        let v: rusty_serde::Value = rusty_serde::json::from_str(&text).expect("json");
        v["Posted"].as_u64().expect("posted")
    };
    (post("mine"), post("other"))
}

fn brief(dir: &Path) -> u64 {
    rusty_bbp_host::open_driver(dir, &TaskId(TASK.into()))
        .expect("driver")
        .state
        .brief
        .expect("brief")
        .0
}

// ---------------------------------------------------------------- gateway

struct Harness {
    client: mcp::Client,
    shutdown: CancellationToken,
}

/// A gateway with `jwtAuth` and `lelPolicy` over the `bbp` target for the
/// store at `store`, policies in `policies`, and a classic client presenting
/// `bearer`.
async fn start(
    store: &Path,
    policies: &Path,
    audience: &str,
    bearer: &str,
) -> Result<Harness, String> {
    let port = free_port();
    let jwks = policies.join("jwks.json");
    let jwk = orch_token::jwk(&key()).expect("public key");
    std::fs::write(&jwks, json!({ "keys": [jwk] }).to_string()).expect("should write the JWKS");
    let yaml = format!(
        r#"
binds:
  - port: {port}
    listeners:
      - routes:
          - name: mcp
            matches:
              - path:
                  pathPrefix: /mcp
            policies:
              jwtAuth:
                issuer: "{ISSUER}"
                audiences: ["{audience}"]
                jwks:
                  file: "{jwks}"
              lelPolicy:
                dir: "{policies}"
            backends:
              - mcp:
                  targets:
                    - name: bbp
                      mode: per_session
                      stdio:
                        cmd: "{bbp}"
                        env:
                          BBP_CATALOGUE: claims
                        session:
                          cmd: "{bbp}"
                          env:
                            BBP_SESSION: "yes"
                            BBP_DIR: "{store}"
                            BBP_TASK: "{{{{jwt.lel.task}}}}"
                            BBP_PRINCIPAL: "{{{{jwt.lel.lens}}}}"
                            BBP_CLAIM: "{{{{jwt.lel.claim}}}}"
                            LEL_E2E_LAUNCHES: "{launches}"
"#,
        jwks = yaml_path(&jwks),
        policies = yaml_path(policies),
        store = yaml_path(store),
        launches = yaml_path(&launches(policies)),
        bbp = fixture(),
    );
    let config = Config::from_yaml(&yaml).expect("config should parse");
    config.validate().expect("config should validate");
    let gateway = common::build(&config, None)
        .await
        .expect("gateway should build");
    let shutdown = CancellationToken::new();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("should parse");
    let _serving = common::serve(gateway, vec![addr], shutdown.clone())
        .await
        .expect("gateway should bind");
    let mut config = mcp::HttpConfig::new(format!("http://127.0.0.1:{port}/mcp"));
    config.bearer_token = Some(bearer.to_owned());
    let client = mcp::connect_classic(config)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Harness { client, shutdown })
}

impl Harness {
    async fn tools(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .client
            .list_tools()
            .await
            .expect("tools/list should succeed")
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        names.sort();
        names
    }

    /// A call's text, and whether the tool reported an error; `Err` when the
    /// gateway refused the call itself.
    async fn call(&self, name: &str, args: &str) -> Result<(String, bool), String> {
        let args = Args::from_json_str(args).expect("test arguments are JSON");
        let result = self
            .client
            .call_tool(name, Some(args))
            .await
            .map_err(|err| err.to_string())?;
        Ok((mcp::text(&result.content), result.is_error.unwrap_or(false)))
    }

    async fn stop(self) {
        let _ = self.client.close().await;
        self.shutdown.cancel();
    }
}

/// The file each session child appends a line to when it starts (the
/// fixture's `LEL_E2E_LAUNCHES` hook); the catalogue base child doesn't.
fn launches(policies: &Path) -> std::path::PathBuf {
    policies.join("launches")
}

/// How many session children the gateway has started.
fn session_children(policies: &Path) -> usize {
    std::fs::read_to_string(launches(policies)).map_or(0, |s| s.lines().count())
}

/// A store with the task and two claims, a policy dir, and their temp dir.
fn setup() -> (tempfile::TempDir, (u64, u64)) {
    setup_with(lens("critic", 1))
}

/// [`setup`] with the critic's BBP role given.
fn setup_with(critic: Role) -> (tempfile::TempDir, (u64, u64)) {
    let dir = tempfile::tempdir().expect("should create a temp dir");
    std::fs::create_dir(dir.path().join("store")).expect("mkdir");
    std::fs::create_dir(dir.path().join("lenses")).expect("mkdir");
    std::fs::write(dir.path().join("lenses").join("critic.toml"), CRITIC).expect("write");
    let claims = board(&dir.path().join("store"), critic);
    (dir, claims)
}

fn evidence(op: &str, claim: u64, brief: u64) -> String {
    format!(
        r#"{{"op":"{op}","kind":"evidence","claim":{claim},"direction":"support","evidence_kind":"cited","strength":1,"refs":["art:{brief}"],"evidence":["art:{brief}"]}}"#
    )
}

#[rusty_tokio::test]
async fn a_critic_posts_evidence_on_its_claim_through_the_gateway() {
    let (dir, (mine, other)) = setup();
    let store = dir.path().join("store");
    let b = brief(&store);
    let h = start(
        &store,
        &dir.path().join("lenses"),
        AUDIENCE,
        &token_for(mine),
    )
    .await
    .expect("handshake");

    // The policy hides put_artifact; everything else the critic may use is listed.
    let tools = h.tools().await;
    assert!(tools.contains(&"bbp_post".to_owned()), "{tools:?}");
    assert!(!tools.contains(&"bbp_put_artifact".to_owned()), "{tools:?}");

    let (text, err) = h
        .call("bbp_post", &evidence("e-mine", mine, b))
        .await
        .expect("call");
    assert!(!err, "{text}");
    let (card, err) = h
        .call("bbp_claim_card", &format!(r#"{{"claim":{mine}}}"#))
        .await
        .expect("call");
    assert!(!err && card.contains("critic"), "{card}");
    assert_eq!(session_children(&dir.path().join("lenses")), 1);

    // Reads are task-wide; writes are pinned to the token's claim (O1 a).
    let (text, err) = h
        .call("bbp_claim_card", &format!(r#"{{"claim":{other}}}"#))
        .await
        .expect("call");
    assert!(!err, "{text}");
    let (text, err) = h
        .call("bbp_post", &evidence("e-other", other, b))
        .await
        .expect("call");
    assert!(err && text.contains("Forbidden"), "{text}");

    h.stop().await;
}

#[rusty_tokio::test]
async fn an_out_of_policy_tool_is_refused_by_the_gateway() {
    let (dir, (mine, _)) = setup();
    let store = dir.path().join("store");
    let h = start(
        &store,
        &dir.path().join("lenses"),
        AUDIENCE,
        &token_for(mine),
    )
    .await
    .expect("handshake");
    let refused = h
        .call(
            "bbp_put_artifact",
            r#"{"op":"s","kind":"source","origin":"x","retrieved_at":"now","excerpt":"y"}"#,
        )
        .await;
    assert!(
        matches!(&refused, Err(_) | Ok((_, true))),
        "a hidden tool must not run: {refused:?}"
    );
    h.stop().await;
}

#[rusty_tokio::test]
async fn a_token_for_another_audience_reaches_nothing() {
    let (dir, (mine, _)) = setup();
    let store = dir.path().join("store");
    let started = start(
        &store,
        &dir.path().join("lenses"),
        "some-other-gateway",
        &token_for(mine),
    )
    .await;
    assert!(started.is_err(), "a wrong audience must be refused");
    assert_eq!(session_children(&dir.path().join("lenses")), 0);
}

#[rusty_tokio::test]
async fn a_closed_task_refuses_the_session() {
    let (dir, (mine, _)) = setup();
    let store = dir.path().join("store");
    let b = brief(&store);
    let task = TaskId(TASK.into());
    let rev = admin::card(&store, &task).expect("card").rev;
    let closed =
        rusty_bbp_host::human::perform(&store, &task, "close", &[], Some(rev)).expect("close");
    assert_eq!(closed, Response::Ok);
    let h = start(
        &store,
        &dir.path().join("lenses"),
        AUDIENCE,
        &token_for(mine),
    )
    .await
    .expect("handshake");
    let refused = h.call("bbp_post", &evidence("e-late", mine, b)).await;
    assert!(
        matches!(&refused, Err(e) if e.contains("BadCredential"))
            || matches!(&refused, Ok((t, true)) if t.contains("BadCredential")),
        "{refused:?}"
    );
    h.stop().await;
}

/// Refusals at the gateway's door: no `tools/list`, no session child started.
async fn refused_at_the_door(bearer: &str) {
    let (dir, _) = setup();
    let lenses = dir.path().join("lenses");
    let started = start(&dir.path().join("store"), &lenses, AUDIENCE, bearer).await;
    assert!(started.is_err(), "the gateway must refuse this token");
    assert_eq!(
        session_children(&lenses),
        0,
        "a refused token starts no child"
    );
}

#[rusty_tokio::test]
async fn a_token_with_a_bad_signature_reaches_nothing() {
    let (_, (mine, _)) = setup();
    let token = token_for(mine);
    // Flip one character of the signature segment; header and claims stay valid.
    let (head, sig) = token.rsplit_once('.').expect("a JWT has three segments");
    let flipped = if sig.starts_with('A') { 'B' } else { 'A' };
    let forged = format!("{head}.{flipped}{}", &sig[1..]);
    refused_at_the_door(&forged).await;
}

#[rusty_tokio::test]
async fn an_expired_token_reaches_nothing() {
    let (_, (mine, _)) = setup();
    // Issued two hours ago with a 600 s lifetime: well past any clock leeway.
    refused_at_the_door(&token_at(mine, now() - 7200)).await;
}

#[rusty_tokio::test]
async fn bbp_refuses_a_post_the_lens_role_lacks() {
    // Here the critic's BBP role posts claims only. The policy lets it call
    // bbp_post and the pin passes evidence on its own claim, so the refusal
    // is BBP's role check.
    let critic = Role::new("critic", 1)
        .post(&[MessageKind::Claim])
        .read_artifacts(&[ArtifactKind::Brief]);
    let (dir, (mine, _)) = setup_with(critic);
    let store = dir.path().join("store");
    let b = brief(&store);
    let h = start(
        &store,
        &dir.path().join("lenses"),
        AUDIENCE,
        &token_for(mine),
    )
    .await
    .expect("handshake");
    let (text, err) = h
        .call("bbp_post", &evidence("e-norole", mine, b))
        .await
        .expect("call");
    assert!(err && text.contains("Forbidden"), "{text}");
    h.stop().await;
}

#[rusty_tokio::test]
async fn a_paused_task_refuses_the_session() {
    let (dir, (mine, _)) = setup();
    let store = dir.path().join("store");
    let b = brief(&store);
    let paused = admin::pause(
        &store,
        &TaskId(TASK.into()),
        PauseReason::SpendCeiling,
        "test",
        OpId("p-1".into()),
    )
    .expect("pause");
    assert!(!matches!(paused, Response::Rejected(_)), "{paused:?}");
    let h = start(
        &store,
        &dir.path().join("lenses"),
        AUDIENCE,
        &token_for(mine),
    )
    .await
    .expect("handshake");
    let refused = h.call("bbp_post", &evidence("e-paused", mine, b)).await;
    assert!(
        matches!(&refused, Err(e) if e.contains("WrongState"))
            || matches!(&refused, Ok((t, true)) if t.contains("WrongState")),
        "{refused:?}"
    );
    h.stop().await;
}
