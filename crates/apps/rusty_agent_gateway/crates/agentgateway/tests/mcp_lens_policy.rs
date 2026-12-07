//! End-to-end tests for `lelPolicy` (Let Em Loose #1378, D223).
//!
//! The unit tests in `agentgateway-mcp` cover parsing and selection. These
//! cover the wiring: policies load from a directory, a verified token picks
//! one by `lel.lens` and `lel.policy`, the listing is filtered, a hidden tool
//! can't be called, and an unknown lens sees nothing. Skill packs (#1381):
//! loaded from a Factory checkout's `domains.json`, a lens lists and reads
//! only its own packs, and upstream resources stay hidden.

use std::net::SocketAddr;
use std::time::{SystemTime, UNIX_EPOCH};

use agentgateway_config::Config;
use agentgateway_mcp::policy_digest;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use rusty_tokio::sync::CancellationToken;
use serde_json::{Value, json};

mod common;
use common::mcp;
use common::{free_port, yaml_path};

const ISSUER: &str = "https://auth.example.com";
const KID: &str = "lens-test-key";
const RESOURCE: &str = "https://gateway.example.com/mcp";

static KEY: std::sync::OnceLock<(Vec<u8>, Value)> = std::sync::OnceLock::new();

fn keys() -> (EncodingKey, Value) {
    let (der, jwks) = KEY.get_or_init(|| {
        use rsa::{PrivateKey, pkcs1::EncodeRsaPrivateKey, traits::PublicKeyParts};
        // rsa 0.10 takes a rand_core 0.10 RNG: its own OS RNG, through its re-exports.
        use rsa::sha2::digest::common::getrandom::SysRng;

        let private = PrivateKey::new(&mut SysRng, 2048).expect("should generate a key");
        let der = private
            .to_pkcs1_der()
            .expect("should encode")
            .as_bytes()
            .to_vec();
        let b64 = |bytes: Vec<u8>| rusty_base64::encode_url_safe_no_pad(&bytes);
        let jwks = json!({
            "keys": [{
                "kty": "RSA", "use": "sig", "alg": "RS256", "kid": KID,
                "n": b64(private.n().to_be_bytes_trimmed_vartime().into_vec()),
                "e": b64(private.e().to_be_bytes_trimmed_vartime().into_vec()),
            }]
        });
        (der, jwks)
    });
    (EncodingKey::from_rsa_der(der), jwks.clone())
}

fn token(extra: Value) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock should be after the epoch")
        .as_secs();
    let mut claims = json!({ "iss": ISSUER, "aud": RESOURCE, "exp": now + 3600 });
    if let (Some(claims), Value::Object(extra)) = (claims.as_object_mut(), extra) {
        claims.extend(extra);
    }
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(KID.into());
    encode(&header, &claims, &keys().0).expect("should sign")
}

fn mock_server() -> String {
    let mut path = std::env::current_exe().expect("test binary should have a path");
    path.pop();
    path.pop();
    path.push("examples");
    path.push(format!("mock_mcp_server{}", std::env::consts::EXE_SUFFIX));
    assert!(path.exists(), "fixture not built at {}", path.display());
    yaml_path(&path)
}

const CRITIC: &str = "schema = 1\nlens = \"critic\"\nrole = \"critic\"\n\n[tools]\nallow = [\"sandbox_read\", \"sandbox_list\"]\n";

const BUILDER: &str = "schema = 1\nlens = \"builder\"\nrole = \"builder\"\n\n[tools]\nallow = [\"sandbox_*\"]\ndeny = [\"sandbox_rm\"]\n\n[skills]\npacks = [\"rust\"]\n";

const DOMAINS: &str = r#"{
  "rust": {"knowledge": ["knowledge/rust-expert.md"], "standards": ["standards/rust.md"]},
  "terminal": {"knowledge": ["knowledge/terminal-emulator-expert.md"]}
}"#;

/// A config with `jwtAuth` and `lelPolicy` (policies plus a Factory checkout
/// whose map is `domains`) over a `sandbox` target, its port, and the temp
/// dir holding the files.
fn setup(domains: &str) -> (Config, u16, tempfile::TempDir) {
    let port = free_port();
    let dir = tempfile::tempdir().expect("should create a temp dir");
    let jwks = dir.path().join("jwks.json");
    std::fs::write(&jwks, keys().1.to_string()).expect("should write the JWKS");
    let policies = dir.path().join("lenses");
    std::fs::create_dir(&policies).expect("should create the policy dir");
    std::fs::write(policies.join("critic.toml"), CRITIC).expect("should write");
    std::fs::write(policies.join("builder.toml"), BUILDER).expect("should write");
    std::fs::write(policies.join("README.md"), "not a policy").expect("should write");
    let factory = dir.path().join("factory");
    for (path, text) in [
        ("domains.json", domains),
        ("knowledge/rust-expert.md", "# Rust expert"),
        ("standards/rust.md", "# Rust standards"),
        ("knowledge/terminal-emulator-expert.md", "# VT expert"),
    ] {
        let file = factory.join(path);
        std::fs::create_dir_all(file.parent().expect("has a parent")).expect("should mkdir");
        std::fs::write(file, text).expect("should write");
    }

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
                factory: "{factory}"
            backends:
              - mcp:
                  targets:
                    - name: sandbox
                      mode: pooled
                      stdio:
                        cmd: "{server}"
                        env:
                          MOCK_LABEL: sandbox
                          MOCK_TOOLS: "read,list,exec,rm"
                          MOCK_RESOURCES: "memo:upstream"
"#,
        jwks = yaml_path(&jwks),
        policies = yaml_path(&policies),
        factory = yaml_path(&factory),
        server = mock_server()
    );
    let config = Config::from_yaml(&yaml).expect("config should parse");
    config.validate().expect("config should validate");
    (config, port, dir)
}

struct Harness {
    client: mcp::Client,
    shutdown: CancellationToken,
    _dir: tempfile::TempDir,
}

impl Harness {
    /// A gateway with `jwtAuth` and `lelPolicy` over a `sandbox` target, and a
    /// client presenting `bearer`.
    async fn start(bearer: &str) -> Harness {
        let (config, port, dir) = setup(DOMAINS);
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
        let client = mcp::connect_with(config)
            .await
            .expect("client should complete the MCP handshake");
        Harness {
            client,
            shutdown,
            _dir: dir,
        }
    }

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

    async fn call(&self, name: &str) -> Result<String, String> {
        let result = self
            .client
            .call_tool(name, None)
            .await
            .map_err(|err| err.to_string())?;
        Ok(mcp::text(&result.content))
    }

    async fn skills(&self) -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> = self
            .client
            .list_resources()
            .await
            .expect("resources/list should succeed")
            .into_iter()
            .map(|r| {
                let digest = r
                    .meta
                    .as_ref()
                    .and_then(|m| m.get("lel.pack_digest"))
                    .and_then(|d| d.as_str())
                    .unwrap_or_default()
                    .to_owned();
                (r.uri, digest)
            })
            .collect();
        found.sort();
        found
    }

    async fn read(&self, uri: &str) -> Result<String, String> {
        let result = self
            .client
            .read_resource(uri)
            .await
            .map_err(|err| err.to_string())?;
        match result.contents.first().expect("one content block") {
            mcp::proto::ResourceContents::Text { text, .. } => Ok(text.clone()),
            other => panic!("expected text contents, got {other:?}"),
        }
    }

    async fn stop(self) {
        let _ = self.client.close().await;
        self.shutdown.cancel();
    }
}

fn lens(name: &str, file: &str) -> String {
    token(json!({ "lel.lens": name, "lel.policy": policy_digest(file.as_bytes()) }))
}

#[rusty_tokio::test]
async fn a_critic_token_sees_and_calls_only_read_tools() {
    let harness = Harness::start(&lens("critic", CRITIC)).await;
    assert_eq!(harness.tools().await, ["sandbox_list", "sandbox_read"]);
    assert_eq!(
        harness.call("sandbox_read").await,
        Ok("sandbox:read".into())
    );
    let err = harness
        .call("sandbox_exec")
        .await
        .expect_err("a tool hidden from the listing must be refused on call");
    assert!(err.contains("not permitted"), "got: {err}");
    harness.stop().await;
}

#[rusty_tokio::test]
async fn a_builder_token_gets_its_own_policy() {
    let harness = Harness::start(&lens("builder", BUILDER)).await;
    assert_eq!(
        harness.tools().await,
        ["sandbox_exec", "sandbox_list", "sandbox_read"],
        "deny wins over the glob"
    );
    harness.stop().await;
}

#[rusty_tokio::test]
async fn an_unknown_lens_or_a_stale_digest_sees_nothing() {
    for bearer in [lens("admin", CRITIC), lens("critic", BUILDER)] {
        let harness = Harness::start(&bearer).await;
        assert!(harness.tools().await.is_empty());
        assert!(harness.call("sandbox_read").await.is_err());
        harness.stop().await;
    }
}

#[rusty_tokio::test]
async fn a_lens_token_lists_and_reads_only_its_skill_packs() {
    let harness = Harness::start(&lens("builder", BUILDER)).await;
    let skills = harness.skills().await;
    let uris: Vec<&str> = skills.iter().map(|(uri, _)| uri.as_str()).collect();
    assert_eq!(
        uris,
        [
            "skill://rust/knowledge/rust-expert.md",
            "skill://rust/standards/rust.md"
        ],
        "only the rust pack, and no upstream resource"
    );
    assert!(
        skills.iter().all(|(_, digest)| digest.len() == 64),
        "each listing carries the pack digest: {skills:?}"
    );
    assert_eq!(
        harness.read("skill://rust/knowledge/rust-expert.md").await,
        Ok("# Rust expert".into())
    );
    for uri in [
        "skill://terminal/knowledge/terminal-emulator-expert.md",
        "skill://rust/../terminal/knowledge/terminal-emulator-expert.md",
        "sandbox+memo:upstream",
        "memo:upstream",
    ] {
        assert!(harness.read(uri).await.is_err(), "{uri} must be refused");
    }
    harness.stop().await;
}

#[rusty_tokio::test]
async fn a_lens_without_skills_or_with_a_stale_digest_reads_none() {
    for bearer in [lens("critic", CRITIC), lens("builder", CRITIC)] {
        let harness = Harness::start(&bearer).await;
        assert!(harness.skills().await.is_empty());
        assert!(
            harness
                .read("skill://rust/knowledge/rust-expert.md")
                .await
                .is_err()
        );
        harness.stop().await;
    }
}

#[rusty_tokio::test]
async fn a_bad_skill_catalog_stops_startup() {
    for (domains, why) in [
        (
            r#"{"rust": {"knowledge": ["../lenses/critic.toml"]}}"#,
            "a path leaving the checkout",
        ),
        (
            r#"{"rust": {"knowledge": ["knowledge/missing.md"]}}"#,
            "a missing file",
        ),
        (
            r#"{"rust": {"tools": ["x"]}}"#,
            "a key this gateway can't read",
        ),
        ("not json", "a map that is not JSON"),
    ] {
        let (config, _port, _dir) = setup(domains);
        let Err(err) = common::build(&config, None).await else {
            panic!("{why} should stop startup");
        };
        let err = format!("{err:#}");
        assert!(err.contains("lelPolicy"), "{why}: {err}");
    }
}

/// Builds the gateway over a Factory checkout changed by `edit` after
/// `setup` wrote it, and returns startup's error.
async fn startup_error(domains: &str, edit: impl FnOnce(&std::path::Path)) -> String {
    let (config, _port, dir) = setup(domains);
    edit(&dir.path().join("factory"));
    let Err(err) = common::build(&config, None).await else {
        panic!("startup should fail");
    };
    format!("{err:#}")
}

#[rusty_tokio::test]
async fn a_skill_file_over_its_size_limit_stops_startup() {
    let one = r#"{"rust": {"knowledge": ["knowledge/big.md"]}}"#;
    let err = startup_error(one, |factory| {
        let big = vec![b'a'; agentgateway_mcp::MAX_SKILL_FILE_BYTES + 1];
        std::fs::write(factory.join("knowledge/big.md"), big).expect("should write");
    })
    .await;
    assert!(err.contains("over 65536 bytes"), "{err}");

    let padded = format!(
        "{DOMAINS}{}",
        " ".repeat(agentgateway_mcp::MAX_DOMAIN_MAP_BYTES)
    );
    let err = startup_error(&padded, |_| {}).await;
    assert!(
        err.contains("domains.json") && err.contains("over"),
        "{err}"
    );
}

#[rusty_tokio::test]
async fn a_listed_directory_stops_startup() {
    let dir = r#"{"rust": {"knowledge": ["knowledge"]}}"#;
    let err = startup_error(dir, |_| {}).await;
    assert!(err.contains("not a regular file"), "{err}");
}

#[cfg(unix)]
#[rusty_tokio::test]
async fn a_link_out_of_the_factory_root_stops_startup() {
    use std::os::unix::fs::symlink;

    let linked = r#"{"rust": {"knowledge": ["knowledge/escape.md"]}}"#;
    let err = startup_error(linked, |factory| {
        let outside = factory.parent().expect("has a parent").join("outside.md");
        std::fs::write(&outside, "secret").expect("should write");
        symlink(&outside, factory.join("knowledge/escape.md")).expect("should link");
    })
    .await;
    assert!(err.contains("outside the Factory root"), "{err}");

    // The map itself, linked from outside, is refused the same way.
    let err = startup_error(DOMAINS, |factory| {
        let outside = factory.parent().expect("has a parent").join("domains.json");
        std::fs::write(&outside, DOMAINS).expect("should write");
        std::fs::remove_file(factory.join("domains.json")).expect("should remove");
        symlink(&outside, factory.join("domains.json")).expect("should link");
    })
    .await;
    assert!(err.contains("outside the Factory root"), "{err}");

    // A link that stays inside the root is fine.
    let (config, _port, dir) = setup(r#"{"rust": {"knowledge": ["knowledge/alias.md"]}}"#);
    let factory = dir.path().join("factory");
    symlink(
        factory.join("knowledge/rust-expert.md"),
        factory.join("knowledge/alias.md"),
    )
    .expect("should link");
    assert!(common::build(&config, None).await.is_ok());
}
