//! Parser tests, anchored on configuration taken verbatim from agentgateway's
//! own documentation. If upstream YAML stops parsing here, drop-in
//! compatibility has regressed.

use super::*;
use std::time::Duration;

/// `Config::lint` without the note every target lacking `mode` earns, which
/// these fixtures predate. That note has its own tests below.
trait Findings {
    fn findings(&self) -> Vec<String>;
}

impl Findings for Config {
    fn findings(&self) -> Vec<String> {
        self.lint()
            .into_iter()
            .filter(|f| !f.contains("no `mode`"))
            .collect()
    }
}

/// Straight from the agentgateway MCP quickstart.
const UPSTREAM_MCP_EXAMPLE: &str = r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              cors:
                allowOrigins: ["*"]
                allowHeaders: [mcp-protocol-version, content-type, cache-control]
                exposeHeaders: ["Mcp-Session-Id"]
            backends:
              - mcp:
                  targets:
                    - name: everything
                      stdio:
                        cmd: npx
                        args: ["@modelcontextprotocol/server-everything"]
"#;

#[test]
fn parses_the_upstream_mcp_quickstart() {
    let config = Config::from_yaml(UPSTREAM_MCP_EXAMPLE).expect("upstream example should parse");
    config.validate().expect("upstream example should validate");

    let bind = &config.binds[0];
    assert_eq!(bind.port, 3000);

    let route = &bind.listeners[0].routes[0];
    let cors = route
        .policies
        .as_ref()
        .and_then(|p| p.cors.as_ref())
        .expect("cors policy");
    assert_eq!(cors.allow_origins, ["*"]);
    assert_eq!(cors.expose_headers, ["Mcp-Session-Id"]);

    let BackendTarget::Mcp(mcp) = &route.backends[0].target else {
        panic!(
            "expected an mcp backend, got {:?}",
            route.backends[0].target
        );
    };
    let target = &mcp.targets[0];
    assert_eq!(target.name, "everything");
    let McpTargetKind::Stdio(stdio) = &target.kind else {
        panic!("expected a stdio target, got {:?}", target.kind);
    };
    assert_eq!(stdio.cmd, "npx");
    assert_eq!(stdio.args, ["@modelcontextprotocol/server-everything"]);
}

#[test]
fn backend_weight_defaults_to_one() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 8080
    listeners:
      - routes:
          - backends:
              - host: "10.0.0.1:80"
              - host: "10.0.0.2:80"
                weight: 9
"#,
    )
    .expect("should parse");

    let backends = &config.binds[0].listeners[0].routes[0].backends;
    assert_eq!(backends[0].weight, 1);
    assert_eq!(backends[1].weight, 9);
    assert_eq!(
        backends[0].target,
        BackendTarget::Host("10.0.0.1:80".into())
    );
}

#[test]
fn parses_every_route_match_shape() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 8080
    listeners:
      - hostname: api.example.com
        protocol: HTTP
        routes:
          - name: everything
            hostnames: [api.example.com]
            matches:
              - path:
                  pathPrefix: /v1
                method: POST
                headers:
                  - name: x-tenant
                    exact: acme
                  - name: x-trace
                    present: true
                query:
                  - name: debug
                    regex: "^(1|true)$"
            backends:
              - host: "backend:8080"
"#,
    )
    .expect("should parse");
    config.validate().expect("should validate");

    let m = &config.binds[0].listeners[0].routes[0].matches[0];
    assert_eq!(m.path, Some(PathMatch::PathPrefix("/v1".into())));
    assert_eq!(m.method.as_deref(), Some("POST"));
    assert_eq!(m.headers[0].value, HeaderMatchValue::Exact("acme".into()));
    assert_eq!(m.headers[1].value, HeaderMatchValue::Present(true));
    assert_eq!(
        m.query[0].value,
        QueryMatchValue::Regex("^(1|true)$".into())
    );
}

#[test]
fn rejects_a_regex_that_does_not_compile() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 8080
    listeners:
      - routes:
          - matches:
              - path:
                  regex: "["
            backends:
              - host: "backend:8080"
"#,
    )
    .expect("should parse; a bad regex is a validation failure, not a parse one");

    let err = config.validate().expect_err("should not validate");
    assert!(
        err.to_string().contains("regex"),
        "error should name the regex, got: {err}"
    );
}

#[test]
fn rejects_weighting_an_mcp_backend_against_a_host() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - backends:
              - host: "backend:8080"
                weight: 1
              - mcp:
                  targets:
                    - name: t
                      stdio:
                        cmd: echo
                weight: 1
"#,
    )
    .expect("should parse");

    let err = config.validate().expect_err("should not validate");
    assert!(
        err.to_string().contains("MCP backend"),
        "error should explain the MCP restriction, got: {err}"
    );
}

#[test]
fn rejects_wildcard_cors_origin_combined_with_credentials() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              cors:
                allowOrigins: ["*"]
                allowCredentials: true
            backends:
              - host: "backend:8080"
"#,
    )
    .expect("should parse");

    let err = config.validate().expect_err("should not validate");
    assert!(
        err.to_string().contains("allowCredentials"),
        "error should explain the CORS restriction, got: {err}"
    );
}

#[test]
fn accepts_wildcard_cors_origin_without_credentials() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              cors:
                allowOrigins: ["*"]
            backends:
              - host: "backend:8080"
"#,
    )
    .expect("should parse");

    config.validate().expect("a bare wildcard origin is safe");
}

#[test]
fn accepts_cors_credentials_with_explicit_origins() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              cors:
                allowOrigins: ["https://example.com"]
                allowCredentials: true
            backends:
              - host: "backend:8080"
"#,
    )
    .expect("should parse");

    config
        .validate()
        .expect("explicit origins with credentials is the safe combination");
}

#[test]
fn parses_remote_and_sse_targets_with_defaulted_paths() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - backends:
              - mcp:
                  targets:
                    - name: remote
                      mcp:
                        host: mcp.example.com
                        port: 443
                    - name: legacy
                      sse:
                        host: old.example.com
"#,
    )
    .expect("should parse");

    let BackendTarget::Mcp(mcp) = &config.binds[0].listeners[0].routes[0].backends[0].target else {
        panic!("expected an mcp backend");
    };

    let McpTargetKind::Mcp(remote) = &mcp.targets[0].kind else {
        panic!("expected a streamable http target");
    };
    assert_eq!(remote.port, 443);
    assert_eq!(remote.path, "/mcp", "streamable HTTP default path");

    let McpTargetKind::Sse(legacy) = &mcp.targets[1].kind else {
        panic!("expected an sse target");
    };
    assert_eq!(legacy.port, 80, "port defaults to plain HTTP");
    assert_eq!(legacy.path, "/sse", "sse default path");
}

#[test]
fn tool_name_prefixing_is_the_default() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - backends:
              - mcp:
                  targets:
                    - name: t
                      stdio:
                        cmd: echo
"#,
    )
    .expect("should parse");

    let BackendTarget::Mcp(mcp) = &config.binds[0].listeners[0].routes[0].backends[0].target else {
        panic!("expected an mcp backend");
    };
    assert_eq!(mcp.name_mode, NameMode::Prefix);
}

#[test]
fn durations_parse_and_round_trip() {
    let cases = [
        ("100ms", Duration::from_millis(100)),
        ("5s", Duration::from_secs(5)),
        ("2m", Duration::from_secs(120)),
        ("1h", Duration::from_secs(3600)),
    ];
    for (text, expected) in cases {
        let parsed: DurationString = text.parse().expect("should parse");
        assert_eq!(parsed.0, expected, "parsing {text}");
        assert_eq!(parsed.to_string(), text, "round-tripping {text}");
    }
}

#[test]
fn a_bare_number_is_not_a_duration() {
    // Upstream durations are always suffixed. Accepting `5` would leave the
    // unit to the reader, and "5 what" is exactly the ambiguity that makes a
    // timeout policy dangerous.
    let err = "5".parse::<DurationString>().expect_err("should not parse");
    assert!(err.contains("suffix"), "error should be actionable: {err}");
}

#[test]
fn parses_timeout_retry_and_rate_limit_policies() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 8080
    listeners:
      - routes:
          - policies:
              timeout:
                requestTimeout: 30s
                backendRequestTimeout: 10s
              retry:
                attempts: 3
                backoff: 100ms
                codes: [502, 503]
              localRateLimit:
                - maxTokens: 100
                  tokensPerFill: 10
                  fillInterval: 1s
              requestHeaderModifier:
                set:
                  x-gateway: rusty
                remove: [x-internal]
            backends:
              - host: "backend:8080"
"#,
    )
    .expect("should parse");

    let policies = config.binds[0].listeners[0].routes[0]
        .policies
        .as_ref()
        .expect("policies");

    let timeout = policies.timeout.as_ref().expect("timeout");
    assert_eq!(
        timeout.request_timeout.map(Duration::from),
        Some(Duration::from_secs(30))
    );

    let retry = policies.retry.as_ref().expect("retry");
    assert_eq!(retry.attempts, 3);
    assert_eq!(retry.codes, [502, 503]);

    let limit = &policies.local_rate_limit[0];
    assert_eq!(limit.max_tokens, 100);
    assert_eq!(limit.kind, RateLimitKind::Requests);

    let modifier = policies
        .request_header_modifier
        .as_ref()
        .expect("header modifier");
    assert_eq!(modifier.set["x-gateway"], "rusty");
    assert_eq!(modifier.remove, ["x-internal"]);
}

#[test]
fn unknown_fields_are_tolerated_not_fatal() {
    // Upstream ships fields faster than we implement them. Refusing to boot on
    // one we do not know would defeat the point of being a drop-in.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - someFutureField: {enabled: true}
            backends:
              - host: "backend:8080"
"#,
    )
    .expect("an unknown field should not be fatal");
    config.validate().expect("should validate");
}

#[test]
fn lint_reports_policies_that_parse_but_do_nothing() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              extAuthz:
                target: "http://authz:9000"
                includeBody: 4096
              ai:
                promptGuard: {}
            backends:
              - ai:
                  provider:
                    openAI:
                      model: gpt-4o
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        !findings.iter().any(|f| f.contains("extAuthz.includeBody")),
        "the body is forwarded to the authorizer now: {findings:?}"
    );
    assert!(
        !findings.iter().any(|f| f.contains("promptGuard")),
        "a regex guard applies now: {findings:?}"
    );
    assert!(
        !findings
            .iter()
            .any(|f| f.ends_with("policies.extAuthz: parsed but not enforced by this build")),
        "extAuthz itself is enforced now and must not be reported as inert: {findings:?}"
    );
    assert!(
        !findings.iter().any(|f| f.contains("`ai` backend")),
        "the ai backend is served now and must not be reported as inert: {findings:?}"
    );
}

#[test]
fn authorization_rules_parse_in_every_form_upstream_accepts() {
    // A bare string is an allow, which is how upstream's own examples are
    // written; the map forms carry the other two modes.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              mcpAuthorization:
                rules:
                  - 'mcp.tool.name == "echo"'
                  - allow: 'jwt.sub == "u1"'
                  - deny: 'mcp.tool.name == "delete"'
                  - require: 'jwt.iss == "https://auth.example.com"'
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#,
    )
    .expect("should parse");

    let rules = &config.binds[0].listeners[0].routes[0]
        .policies
        .as_ref()
        .expect("policies should be present")
        .mcp_authorization
        .as_ref()
        .expect("policy should be present")
        .rules;

    assert_eq!(
        rules,
        &vec![
            AuthorizationRule::Allow(r#"mcp.tool.name == "echo""#.into()),
            AuthorizationRule::Allow(r#"jwt.sub == "u1""#.into()),
            AuthorizationRule::Deny(r#"mcp.tool.name == "delete""#.into()),
            AuthorizationRule::Require(r#"jwt.iss == "https://auth.example.com""#.into()),
        ]
    );
}

#[test]
fn a_rule_naming_no_mode_is_rejected() {
    // Rather than parsing to an empty rule that quietly does nothing.
    let err = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              mcpAuthorization:
                rules:
                  - comment: 'not a mode'
            backends:
              - host: "127.0.0.1:9"
"#,
    )
    .expect_err("should not parse");
    assert!(err.to_string().contains("one of"), "got: {err}");
}

#[test]
fn rules_are_no_longer_reported_as_inert() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              mcpAuthorization:
                rules:
                  - 'mcp.tool.name == "echo"'
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#,
    )
    .expect("should parse");

    assert_eq!(
        config.findings(),
        Vec::<String>::new(),
        "rules are evaluated now and must not be reported as parsed-but-inert"
    );
}

#[test]
fn guardrails_parse_in_upstreams_shape() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              mcpGuardrails:
                processors:
                  - kind: remote
                    methods: { "tools/call": request, "*/list": response }
                    host: 127.0.0.1:9999
                    failureMode: failOpen
                    timeout: 2s
                    metadata:
                      tenant: 'request.headers["x-tenant"]'
                    requestHeaders:
                      allowed: [x-tenant]
                      disallowed: [authorization]
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#,
    )
    .expect("should parse");

    let guardrails = config.binds[0].listeners[0].routes[0]
        .policies
        .as_ref()
        .expect("policies should be present")
        .mcp_guardrails
        .as_ref()
        .expect("policy should be present");

    let processor = &guardrails.processors[0];
    assert_eq!(processor.methods["tools/call"], Phase::Request);
    assert_eq!(processor.methods["*/list"], Phase::Response);
    assert_eq!(processor.host.as_deref(), Some("127.0.0.1:9999"));
    assert_eq!(processor.failure_mode, Some(FailureMode::FailOpen));
    assert_eq!(
        processor.timeout.map(Duration::from),
        Some(Duration::from_secs(2))
    );
    assert_eq!(
        processor.metadata["tenant"],
        r#"request.headers["x-tenant"]"#
    );
    assert_eq!(
        processor.request_headers.allowed,
        vec!["x-tenant".to_string()]
    );
}

#[test]
fn a_header_filter_lets_the_deny_list_win_case_insensitively() {
    let filter = HeaderFilter {
        allowed: vec!["X-Tenant".into(), "Authorization".into()],
        disallowed: vec!["authorization".into()],
    };
    assert!(filter.allows("x-tenant"));
    assert!(!filter.allows("AUTHORIZATION"));
    assert!(
        !filter.allows("cookie"),
        "a non-empty allow list excludes the rest"
    );

    // Empty forwards everything -- upstream's reading, and the opposite of
    // extAuthz.includeHeaders.
    assert!(HeaderFilter::default().allows("anything"));
}

#[test]
fn lint_reports_guardrails_that_cannot_fire() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              mcpGuardrails:
                processors:
                  - methods: { "logging/setLevel": full }
                    host: 127.0.0.1:9999
                  - methods: { "a*b": full }
                    host: 127.0.0.1:9999
                  - methods: { "tools/call": full }
                    backend: policy-service
                  - methods: { "prompts/*": full, "resources/*": response }
                    host: 127.0.0.1:9999
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("processors[0]") && f.contains("never runs")),
        "a processor keyed on an unserved method must be reported: {findings:?}"
    );
    assert!(
        findings
            .iter()
            .any(|f| f.contains("processors[1]") && f.contains("can never match")),
        "an unmatchable pattern must be reported: {findings:?}"
    );
    assert!(
        !findings.iter().any(|f| f.contains("processors[2]")),
        "a processor naming a `backend` resolves now: {findings:?}"
    );
}

#[test]
fn a_usable_guardrail_lints_clean() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              mcpGuardrails:
                processors:
                  - methods: { "tools/*": full }
                    host: 127.0.0.1:9999
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

/// A route with the given `urlRewrite` over one Streamable HTTP target.
fn one_target_with_rewrite(rewrite: &str) -> Config {
    Config::from_yaml(&format!(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              urlRewrite:
{rewrite}
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#
    ))
    .expect("should parse")
}

#[test]
fn a_full_path_rewrite_over_one_mcp_target_lints_clean() {
    // One target, so there is no ambiguity about whose path is meant.
    assert_eq!(
        one_target_with_rewrite("                path:\n                  full: /rpc").findings(),
        Vec::<String>::new()
    );
}

#[test]
fn an_authority_rewrite_over_one_mcp_target_lints_clean() {
    // Same reasoning as `path.full`: one target, so there is no ambiguity
    // about whose address is meant.
    assert_eq!(
        one_target_with_rewrite("                authority: elsewhere:8080").findings(),
        Vec::<String>::new()
    );
}

#[test]
fn a_prefix_rewrite_needs_exactly_one_path_prefix_match() {
    // Which prefix a request matched is not knowable when the target is
    // dialled, which happens once at startup.
    let findings =
        one_target_with_rewrite("                path:\n                  prefix: /v2").findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("path.prefix") && f.contains("matches on 0")),
        "a route with no pathPrefix match cannot resolve one: {findings:?}"
    );
}

#[test]
fn a_prefix_rewrite_over_one_matched_prefix_lints_clean() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - matches:
              - path:
                  pathPrefix: /mcp
            policies:
              urlRewrite:
                path:
                  prefix: /rpc
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn a_prefix_rewrite_over_two_matched_prefixes_is_reported() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - matches:
              - path:
                  pathPrefix: /mcp
              - path:
                  pathPrefix: /rpc
            policies:
              urlRewrite:
                path:
                  prefix: /internal
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings.iter().any(|f| f.contains("matches on 2")),
        "{findings:?}"
    );
}

#[test]
fn a_path_rewrite_over_more_than_one_target_lints_clean() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              urlRewrite:
                path:
                  full: /rpc
            backends:
              - mcp:
                  targets:
                    - name: a
                      mcp:
                        host: http://localhost:3001/mcp
                    - name: b
                      mcp:
                        host: http://localhost:3002/mcp
"#,
    )
    .expect("should parse");

    assert_eq!(
        config.findings(),
        Vec::<String>::new(),
        "a path rewrite transforms each target's own path, so it generalises"
    );
}

#[test]
fn lint_reports_an_authority_rewrite_over_more_than_one_target() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              urlRewrite:
                authority: elsewhere:8080
                path:
                  full: /rpc
            backends:
              - mcp:
                  targets:
                    - name: a
                      mcp:
                        host: http://localhost:3001/mcp
                    - name: b
                      mcp:
                        host: http://localhost:3002/mcp
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("urlRewrite.authority") && f.contains("point them all at")),
        "an authority over several targets is a collapse, not a redirect: {findings:?}"
    );
    assert!(
        !findings.iter().any(|f| f.contains("urlRewrite.path")),
        "and the path half of the same rewrite still applies: {findings:?}"
    );
}

#[test]
fn lint_reports_a_path_rewrite_over_a_stdio_target() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              urlRewrite:
                path:
                  full: /rpc
            backends:
              - mcp:
                  targets:
                    - name: t
                      stdio:
                        cmd: /bin/true
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("no target here has a path to rewrite")),
        "{findings:?}"
    );
}

#[test]
fn url_rewrite_on_a_host_route_is_not_reported() {
    // Where it does apply, it must stay silent.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              urlRewrite:
                authority: "elsewhere:8080"
            backends:
              - host: "10.0.0.1:8080"
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn a_token_rate_limit_on_an_ai_route_is_not_reported() {
    // It is charged the count the provider reports, so it applies there.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              localRateLimit:
                - maxTokens: 100000
                  tokensPerFill: 100000
                  fillInterval: 1h
                  type: tokens
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn a_token_rate_limit_anywhere_else_is_reported() {
    // Nothing there reports a token count, so the bucket would sit full and
    // refuse nothing -- a rate limit that looks like protection and is not.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              localRateLimit:
                - maxTokens: 100000
                  tokensPerFill: 100000
                  fillInterval: 1h
                  type: tokens
            backends:
              - host: "10.0.0.1:8080"
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("localRateLimit[type=tokens]") && f.contains("never be spent")),
        "{findings:?}"
    );
}

#[test]
fn a_request_limit_beside_a_token_limit_on_an_ai_route_is_fine() {
    // The two kinds coexist: requests are charged before dispatch, tokens
    // after the provider answers.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              localRateLimit:
                - maxTokens: 60
                  tokensPerFill: 60
                  fillInterval: 60s
                - maxTokens: 100000
                  tokensPerFill: 100000
                  fillInterval: 1h
                  type: tokens
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn retry_on_an_mcp_route_is_reported_rather_than_invented() {
    // An MCP route holds a session rather than making a request it could make
    // again: `codes` names statuses nothing there returns, and replaying a
    // `tools/call` after an ambiguous transport error runs the tool twice.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              retry:
                attempts: 2
                codes: [503]
            backends:
              - mcp:
                  targets:
                    - name: alpha
                      mcp: {host: 127.0.0.1, port: 3001, path: /mcp}
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("policies.retry") && f.contains("tools/call")),
        "{findings:?}"
    );
}

#[test]
fn retry_on_an_ai_route_is_not_reported() {
    // It applies there now, so there is nothing to warn about.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              retry:
                attempts: 2
                codes: [429, 503]
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn retry_on_a_host_route_is_not_reported() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              retry:
                attempts: 2
                codes: [503]
            backends:
              - host: "10.0.0.1:8080"
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn a_prefix_rewrite_on_an_ai_route_needs_one_matched_prefix() {
    // An `ai` route resolves one endpoint at startup, before any request
    // exists, so it faces the same question an `mcp` target does: which prefix
    // did the request match? A route matching on none cannot say.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              urlRewrite:
                path:
                  prefix: /openai
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("urlRewrite.path.prefix") && f.contains("exactly one")),
        "{findings:?}"
    );
}

#[test]
fn a_prefix_rewrite_on_an_ai_route_with_one_matched_prefix_is_not_reported() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - matches:
              - path:
                  pathPrefix: /v1
            policies:
              urlRewrite:
                path:
                  prefix: /openai/v1
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn a_full_rewrite_on_an_ai_route_is_not_reported() {
    // `full` needs nothing to anchor on, so a route with no `matches` is fine.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              urlRewrite:
                authority: "egress:15001"
                path:
                  full: /openai/deployments/gpt4o/chat/completions
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn a_response_header_modifier_on_an_mcp_route_is_not_reported() {
    // It applies to the response the gateway itself returns, so there is
    // nothing to warn about.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              responseHeaderModifier:
                set:
                  x-served-by: rusty
            backends:
              - mcp:
                  targets:
                    - name: t
                      mcp:
                        host: http://localhost:3001/mcp
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

/// A federation dialled through `via`, with the given targets.
fn via_config(via: &str, targets: &str) -> Config {
    Config::from_yaml(&format!(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - backends:
              - mcp:
                  via: {via}
                  targets:
{targets}
"#
    ))
    .expect("should parse")
}

#[test]
fn a_via_over_targets_with_distinct_paths_lints_clean() {
    // Collapsing onto one address is the point; the paths are what keep the
    // targets apart afterwards.
    assert_eq!(
        via_config(
            "egress.local:8443",
            "                    - name: a\n                      mcp: { host: a.internal, path: /a }\n             \n                    - name: b\n                      mcp: { host: b.internal, path: /b }"
        )
        .findings(),
        Vec::<String>::new()
    );
}

#[test]
fn lint_reports_two_targets_that_via_would_make_identical() {
    // Same address and same path is the same endpoint federated twice.
    let findings = via_config(
        "egress.local:8443",
        "                    - name: a\n                      mcp: { host: a.internal, path: /mcp }\n         \n                    - name: b\n                      mcp: { host: b.internal, path: /mcp }",
    )
    .findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("`a` and `b`") && f.contains("the same endpoint federated twice")),
        "{findings:?}"
    );
}

#[test]
fn a_via_naming_no_port_keeps_each_targets_own() {
    // Which means two targets on different ports stay distinct even at the
    // same path -- the same rule `urlRewrite.authority` follows.
    assert_eq!(
        via_config(
            "egress.local",
            "                    - name: a\n                      mcp: { host: a.internal, port: 3001, path: /mcp }\n             \n                    - name: b\n                      mcp: { host: b.internal, port: 3002, path: /mcp }"
        )
        .findings(),
        Vec::<String>::new()
    );
}

#[test]
fn lint_reports_a_via_over_stdio_targets() {
    let findings = via_config(
        "egress.local:8443",
        "                    - name: a\n                      stdio: { cmd: /bin/true }",
    )
    .findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("no target here has an address to replace")),
        "{findings:?}"
    );
}

#[test]
fn a_clean_config_lints_clean() {
    let config = Config::from_yaml(UPSTREAM_MCP_EXAMPLE).expect("should parse");
    assert_eq!(
        config.findings(),
        Vec::<String>::new(),
        "the quickstart config is fully supported and should produce no findings"
    );
}

#[test]
fn config_round_trips_through_yaml() {
    let config = Config::from_yaml(UPSTREAM_MCP_EXAMPLE).expect("should parse");
    let reserialized = serde_yaml::to_string(&config).expect("should serialize");
    let reparsed = Config::from_yaml(&reserialized).expect("should re-parse");
    assert_eq!(config, reparsed);
}

#[test]
fn an_empty_config_is_rejected() {
    let err = Config::from_yaml("binds: []")
        .expect("should parse")
        .validate()
        .expect_err("a gateway that listens nowhere is a mistake, not a config");
    assert!(err.to_string().contains("no binds"));
}

#[test]
fn an_ai_policy_reports_only_the_sub_policies_it_cannot_act_on() {
    // A single finding for the whole of `ai` was accurate while none of it was
    // implemented, and would be a lie now: an operator who reads "not
    // enforced" and sees their `prompts` working has no idea what else is
    // silently ignored.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              ai:
                modelAliases:
                  fast: gpt-4o-mini
                prompts:
                  prepend:
                    - role: system
                      content: Be brief.
                defaults:
                  temperature: 0.2
                overrides:
                  max_tokens: 512
                promptGuard:
                  request: []
                routes: {}
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings.iter().any(|f| f.contains("policies.ai.routes")),
        "{findings:?}"
    );
    for implemented in [
        "modelAliases",
        "prompts",
        "defaults",
        "overrides",
        "promptGuard",
    ] {
        assert!(
            !findings.iter().any(|f| f.contains(implemented)),
            "`{implemented}` applies and must not be reported: {findings:?}"
        );
    }
}

#[test]
fn every_cache_breakpoint_applies_now_that_tools_are_translated() {
    // `cacheTools` was reported while `tools` were dropped on the way to
    // Anthropic, because there was no tool block to mark. There is one now.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              ai:
                promptCaching:
                  cacheSystem: true
                  cacheMessages: true
                  cacheTools: true
            backends:
              - ai:
                  provider:
                    anthropic: {}
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn an_ai_policy_this_build_fully_implements_is_silent() {
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              ai:
                promptCaching:
                  cacheSystem: true
                  minTokens: 2048
                  cacheMessageOffset: 1
            backends:
              - ai:
                  provider:
                    anthropic: {}
"#,
    )
    .expect("should parse");

    assert_eq!(config.findings(), Vec::<String>::new());
}

#[test]
fn a_moderation_rule_parses_in_the_shape_upstream_writes_it() {
    // `openAIModeration` keeps upstream's capitalisation, and its credential
    // sits under `policies.backendAuth` because upstream reuses its whole
    // backend policy type for the call.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              ai:
                promptGuard:
                  request:
                    - openAIModeration:
                        model: text-moderation-stable
                        policies:
                          backendAuth:
                            key: sk-moderation
                      rejection:
                        status: 451
                        body: not allowed here
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    let rule = &config.binds[0].listeners[0].routes[0]
        .policies
        .as_ref()
        .expect("policies")
        .ai
        .as_ref()
        .expect("ai")
        .prompt_guard
        .as_ref()
        .expect("promptGuard")
        .request[0];
    let moderation = rule.open_ai_moderation.as_ref().expect("openAIModeration");
    assert_eq!(moderation.model.as_deref(), Some("text-moderation-stable"));
    assert!(matches!(
        moderation
            .policies
            .as_ref()
            .and_then(|policies| policies.backend_auth.as_ref()),
        Some(BackendAuth::Key(key)) if key == "sk-moderation"
    ));
    assert_eq!(rule.rejection.as_ref().expect("rejection").status, 451);

    // It applies now, so it is no longer one of the keys the lint names.
    assert!(
        !config
            .findings()
            .iter()
            .any(|f| f.contains("openAIModeration")),
        "{:?}",
        config.findings()
    );
}

#[test]
fn a_moderation_rule_on_the_response_phase_is_reported() {
    // Upstream's response guard has no moderation variant: a config naming one
    // there does not load upstream at all, so there is no behaviour to be
    // faithful to and nothing here inspects the answer.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              ai:
                promptGuard:
                  response:
                    - openAIModeration: {}
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    let findings = config.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("response[0].openAIModeration")
                && f.contains("request phase only")),
        "{findings:?}"
    );
}

#[test]
fn a_moderation_rule_keeps_the_backend_policies_it_does_not_read() {
    // Only `backendAuth` changes what this build sends. The rest is kept so an
    // upstream config loads rather than being rejected key by key.
    let config = Config::from_yaml(
        r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              ai:
                promptGuard:
                  request:
                    - openAIModeration:
                        policies:
                          backendTLS:
                            insecure: true
                          requestHeaderModifier:
                            add:
                              x-trace: "1"
            backends:
              - ai:
                  provider:
                    openAI: {}
"#,
    )
    .expect("should parse");

    let policies = config.binds[0].listeners[0].routes[0]
        .policies
        .as_ref()
        .expect("policies")
        .ai
        .as_ref()
        .expect("ai")
        .prompt_guard
        .as_ref()
        .expect("promptGuard")
        .request[0]
        .open_ai_moderation
        .as_ref()
        .expect("openAIModeration")
        .policies
        .as_ref()
        .expect("policies");
    assert!(policies.backend_auth.is_none());
    assert!(policies.rest.contains_key("backendTLS"));
    assert!(policies.rest.contains_key("requestHeaderModifier"));
}

const TWO_TARGETS: &str = r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - backends:
              - mcp:
                  targets:
                    - name: board
                      mcp: { host: 127.0.0.1, port: 7300 }
                      mode: pooled
                      connections: 4
                    - name: sandbox
                      stdio: { cmd: sandbox }
"#;

#[test]
fn mode_and_connections_parse_and_a_missing_mode_is_per_session() {
    let config = Config::from_yaml(TWO_TARGETS).expect("fixture parses");
    let BackendTarget::Mcp(mcp) = &config.binds[0].listeners[0].routes[0].backends[0].target else {
        panic!("an mcp backend");
    };
    assert_eq!(mcp.targets[0].mode(), UpstreamMode::Pooled);
    assert_eq!(mcp.targets[0].connections, Some(4));
    assert_eq!(mcp.targets[1].mode, None);
    assert_eq!(mcp.targets[1].mode(), UpstreamMode::PerSession);
}

#[test]
fn a_target_without_mode_is_named_by_lint() {
    let findings = Config::from_yaml(TWO_TARGETS)
        .expect("fixture parses")
        .lint();
    let notes: Vec<&String> = findings
        .iter()
        .filter(|f| f.contains("no `mode`"))
        .collect();
    assert_eq!(notes.len(), 1, "{findings:?}");
    assert!(notes[0].contains("`sandbox`"), "{}", notes[0]);
    assert!(notes[0].contains("per_session"), "{}", notes[0]);
}

#[test]
fn every_mode_spells_as_documented() {
    for (text, mode) in [
        ("pooled", UpstreamMode::Pooled),
        ("per_credential", UpstreamMode::PerCredential),
        ("per_session", UpstreamMode::PerSession),
    ] {
        let parsed: UpstreamMode =
            serde_json::from_str(&format!("\"{text}\"")).expect("documented spelling");
        assert_eq!(parsed, mode);
    }
    assert!(serde_json::from_str::<UpstreamMode>("\"perSession\"").is_err());
}

const LENS_ROUTE: &str = r#"
binds:
  - port: 3000
    listeners:
      - routes:
          - policies:
              lelPolicy:
                dir: /srv/lel/policies
            backends:
              - mcp:
                  targets:
                    - name: sandbox
                      mode: pooled
                      stdio: { cmd: sandbox }
"#;

#[test]
fn lel_policy_parses_and_without_jwt_auth_lint_says_it_denies_everything() {
    let config = Config::from_yaml(LENS_ROUTE).expect("fixture parses");
    let policies = &config.binds[0].listeners[0].routes[0].policies;
    assert_eq!(
        policies
            .as_ref()
            .and_then(|p| p.lel_policy.as_ref())
            .map(|p| p.dir.as_str()),
        Some("/srv/lel/policies")
    );
    let findings = config.lint();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("lelPolicy") && f.contains("denies every tool")),
        "{findings:?}"
    );
}

#[test]
fn lel_policy_revoked_is_optional_and_read_when_set() {
    let config = Config::from_yaml(LENS_ROUTE).expect("fixture parses");
    let unset = config.binds[0].listeners[0].routes[0]
        .policies
        .as_ref()
        .and_then(|p| p.lel_policy.as_ref())
        .and_then(|p| p.revoked.clone());
    assert_eq!(unset, None);

    let with = LENS_ROUTE.replace(
        "dir: /srv/lel/policies",
        "dir: /srv/lel/policies\n                revoked: /srv/lel/revoked.jsonl",
    );
    let config = Config::from_yaml(&with).expect("parses with `revoked`");
    let revoked = config.binds[0].listeners[0].routes[0]
        .policies
        .as_ref()
        .and_then(|p| p.lel_policy.as_ref())
        .and_then(|p| p.revoked.clone());
    assert_eq!(revoked.as_deref(), Some("/srv/lel/revoked.jsonl"));
}

fn call_log_of(yaml: &str) -> (Option<String>, Vec<String>) {
    let config = Config::from_yaml(yaml).expect("parses");
    let log = config.binds[0].listeners[0].routes[0]
        .policies
        .as_ref()
        .and_then(|p| p.lel_policy.as_ref())
        .and_then(|p| p.call_log.clone());
    (log, config.lint())
}

#[test]
fn lel_policy_call_log_is_optional_and_linted() {
    let (unset, _) = call_log_of(LENS_ROUTE);
    assert_eq!(unset, None);

    // `/srv/...` has no drive, so it is not absolute on Windows.
    let root = if cfg!(windows) {
        "C:/srv/lel"
    } else {
        "/srv/lel"
    };
    let with = |path: &str| {
        LENS_ROUTE.replace(
            "dir: /srv/lel/policies",
            &format!("dir: {root}/policies\n                callLog: {path}"),
        )
    };
    let calls = format!("{root}/calls");
    let (set, findings) = call_log_of(&with(&calls));
    assert_eq!(set.as_deref(), Some(calls.as_str()));
    assert!(
        !findings.iter().any(|f| f.contains("callLog")),
        "{findings:?}"
    );

    let (_, findings) = call_log_of(&with("calls"));
    assert!(
        findings
            .iter()
            .any(|f| f.contains("callLog") && f.contains("absolute")),
        "{findings:?}"
    );
    let (_, findings) = call_log_of(&with(&format!("{root}/policies/calls")));
    assert!(
        findings
            .iter()
            .any(|f| f.contains("callLog") && f.contains("inside")),
        "{findings:?}"
    );
}
