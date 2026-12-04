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
use std::time::{SystemTime, UNIX_EPOCH};

use agentgateway_config::Config;
use agentgateway_mcp::policy_digest;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use rusty_bbp::{
    ArtifactKind, ClaimsConfig, MessageKind, PrincipalId, Response, Role, RoleId, TaskId,
};
use rusty_bbp_host::admin;
use rusty_bbp_host::mcp::{Binding, Server};
use rusty_bbp_host::profiles::ProfileSet;
use rusty_mcp_server::json::Value as Args;
use rusty_tokio::sync::CancellationToken;
use serde_json::{Value, json};

mod common;
use common::mcp;
use common::{free_port, yaml_path};

const ISSUER: &str = "https://auth.example.com";
const KID: &str = "bbp-test-key";
const RESOURCE: &str = "https://gateway.example.com/mcp";
const TASK: &str = "T1417";

/// A critic: reads everything, posts, stores nothing.
const CRITIC: &str = "schema = 1\nlens = \"critic\"\nrole = \"critic\"\n\n[tools]\nallow = [\"bbp_task_card\", \"bbp_read\", \"bbp_get_artifact\", \"bbp_claims_delta\", \"bbp_claim_card\", \"bbp_claim_line\", \"bbp_post\"]\n";

static KEY: std::sync::OnceLock<(Vec<u8>, Value)> = std::sync::OnceLock::new();

fn keys() -> (EncodingKey, Value) {
    let (der, jwks) = KEY.get_or_init(|| {
        use rsa::{RsaPrivateKey, pkcs1::EncodeRsaPrivateKey, traits::PublicKeyParts};

        let private =
            RsaPrivateKey::new(&mut rand::thread_rng(), 2048).expect("should generate a key");
        let der = private
            .to_pkcs1_der()
            .expect("should encode")
            .as_bytes()
            .to_vec();
        let b64 = |bytes: Vec<u8>| rusty_base64::encode_url_safe_no_pad(&bytes);
        let jwks = json!({
            "keys": [{
                "kty": "RSA", "use": "sig", "alg": "RS256", "kid": KID,
                "n": b64(private.n().to_bytes_be()),
                "e": b64(private.e().to_bytes_be()),
            }]
        });
        (der, jwks)
    });
    (EncodingKey::from_rsa_der(der), jwks.clone())
}

fn sign(claims: Value) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(KID.into());
    encode(&header, &claims, &keys().0).expect("should sign")
}

/// A critic's token for `claim`, with `aud` as given.
fn token_for(claim: u64, aud: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock should be after the epoch")
        .as_secs();
    sign(json!({
        "iss": ISSUER, "aud": aud, "exp": now + 3600,
        "sub": format!("rusty_mill/{claim}/critic/1"),
        "lel.task": TASK, "lel.claim": claim.to_string(), "lel.lens": "critic",
        "lel.role": "critic", "lel.policy": policy_digest(CRITIC.as_bytes()),
    }))
}

fn fixture() -> String {
    let mut path = std::env::current_exe().expect("test binary should have a path");
    path.pop();
    path.pop();
    path.push("examples");
    path.push("bbp_mcp");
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
fn board(dir: &Path) -> (u64, u64) {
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
        vec![lens("architect", 0), lens("critic", 1)],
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
async fn start(store: &Path, policies: &Path, bearer: &str) -> Result<Harness, String> {
    let port = free_port();
    let jwks = policies.join("jwks.json");
    std::fs::write(&jwks, keys().1.to_string()).expect("should write the JWKS");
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
                issuer: {ISSUER}
                audiences: ["{RESOURCE}"]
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
                          BBP_SESSION: "yes"
                          BBP_DIR: "{store}"
                          BBP_TASK: "{TASK}"
                          BBP_PRINCIPAL: catalogue
                        session:
                          cmd: "{bbp}"
                          env:
                            BBP_SESSION: "yes"
                            BBP_DIR: "{store}"
                            BBP_TASK: "{{{{jwt.lel.task}}}}"
                            BBP_PRINCIPAL: "{{{{jwt.lel.lens}}}}"
                            BBP_CLAIM: "{{{{jwt.lel.claim}}}}"
"#,
        jwks = yaml_path(&jwks),
        policies = yaml_path(policies),
        store = yaml_path(store),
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

/// A store with the task and two claims, a policy dir, and their temp dir.
fn setup() -> (tempfile::TempDir, (u64, u64)) {
    let dir = tempfile::tempdir().expect("should create a temp dir");
    std::fs::create_dir(dir.path().join("store")).expect("mkdir");
    std::fs::create_dir(dir.path().join("lenses")).expect("mkdir");
    std::fs::write(dir.path().join("lenses").join("critic.toml"), CRITIC).expect("write");
    let claims = board(&dir.path().join("store"));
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
        &token_for(mine, RESOURCE),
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
        &token_for(mine, RESOURCE),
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
        &token_for(mine, "https://elsewhere.example.com/mcp"),
    )
    .await;
    assert!(started.is_err(), "a wrong audience must be refused");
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
        &token_for(mine, RESOURCE),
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
