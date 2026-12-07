//! Let Em Loose #1382 slice 4a: orch's builder token, end to end through the
//! real gateway (726-sandbox-design §2, §9.6; D-b, D102).
//!
//! orch's own launch path mints the token (`builder::token::mint_for` with
//! `orch-token`), writes it through the session's token guard, and revokes it
//! when the guard drops. The gateway is built from YAML as an operator would
//! write it: `jwtAuth` over a file JWKS holding `orch_token::jwk`, and
//! `lelPolicy` naming the lens directory and orch's revoked list. Neither side
//! is stubbed, so this is the one place the shared contract is checked whole:
//! issuer, audience, ES256 and `kid`, `jti`, `exp`, `lel.lens` and
//! `lel.policy`.
//!
//! Slice 4b, the same token from a jailed agent, is `jailed_agent.rs`.

#![cfg(target_os = "linux")]

use std::time::Duration;

mod support;
use support::*;

#[rusty_tokio::test]
async fn an_orch_token_reaches_its_lens_tools_and_no_others() {
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let token = minted(&signer(PEM, BUILDER), 1, now());
    let client = gateway.client(Some(&token.token)).await.expect("admitted");
    assert_eq!(tools(&client).await, ["sandbox_exec", "sandbox_read"]);
    assert_eq!(
        call(&client, "sandbox_exec").await,
        Ok("sandbox:exec".into())
    );
    let err = call(&client, "sandbox_rm")
        .await
        .expect_err("denied by the lens");
    assert!(err.contains("not permitted"), "got: {err}");
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn no_token_or_a_token_orch_could_not_have_minted_is_refused() {
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let err = refused(gateway.client(None).await);
    assert!(err.contains("401"), "no token, got: {err}");

    // A key the gateway's JWKS does not hold, under orch's own `kid`.
    let forged = minted(&signer(OTHER_PEM, BUILDER), 2, now());
    let err = refused(gateway.client(Some(&forged.token)).await);
    assert!(err.contains("401"), "foreign key, got: {err}");

    // A session that started long enough ago that budget and grace are spent.
    let expired = minted(&signer(PEM, BUILDER), 3, now() - 3 * 3600);
    let err = refused(gateway.client(Some(&expired.token)).await);
    assert!(
        err.contains("401") || err.contains("expired"),
        "expired, got: {err}"
    );
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_gateway_for_another_audience_refuses_orch_tokens() {
    let gateway = Gateway::start("some-other-resource").await;
    let token = minted(&signer(PEM, BUILDER), 4, now());
    let err = refused(gateway.client(Some(&token.token)).await);
    assert!(err.contains("401"), "got: {err}");
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_policy_the_gateway_does_not_hold_reaches_no_tool() {
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let token = minted(&signer(PEM, STALE), 5, now());
    let client = gateway.client(Some(&token.token)).await.expect("admitted");
    assert!(
        tools(&client).await.is_empty(),
        "a stale digest sees nothing"
    );
    assert!(call(&client, "sandbox_read").await.is_err());
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn ending_the_session_revokes_its_token_and_spares_the_others() {
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let orch = signer(PEM, BUILDER);
    let (ending, staying) = (minted(&orch, 6, now()), minted(&orch, 7, now()));
    let ending_file = gateway.hand_out(1, &ending);
    let _staying_file = gateway.hand_out(2, &staying);
    let doomed = gateway.client(Some(&ending.token)).await.expect("admitted");
    let other = gateway
        .client(Some(&staying.token))
        .await
        .expect("admitted");
    assert_eq!(
        call(&doomed, "sandbox_read").await,
        Ok("sandbox:read".into())
    );

    // orch's guard appends the `jti` to the revoked list when it drops.
    drop(ending_file);
    rusty_tokio::time::sleep(Duration::from_millis(2_500)).await;

    let err = call(&doomed, "sandbox_read").await.expect_err("revoked");
    assert!(err.contains("401") || err.contains("revoked"), "got: {err}");
    let err = refused(gateway.client(Some(&ending.token)).await);
    assert!(
        err.contains("401") || err.contains("revoked"),
        "reconnect, got: {err}"
    );
    assert_eq!(
        call(&other, "sandbox_read").await,
        Ok("sandbox:read".into())
    );
    gateway.shutdown.cancel();
}
