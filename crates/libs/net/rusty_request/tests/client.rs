//! This whole suite drives the crate's `rusty_tokio` backend directly
//! through `tests/common`'s own `rusty_tokio`-based runtime and servers.
//! It runs with and without the `tokio` feature: with it on, it's the
//! proof that the feature is additive -- a request made from inside
//! `rusty_tokio` still runs on `rusty_tokio` with real tokio compiled in
//! (see `src/rt.rs`). See `tests/tokio_feature.rs` for the feature's
//! own real-tokio smoke tests.

mod common;

use common::{http_chunked_response, http_response, run, start_test_server, MemoryReader};
use rusty_request::{Backoff, Body, Client, Error, Json, Multipart, RetryPolicy};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn get_returns_status_headers_and_text() {
    run(async {
        let server = start_test_server(|req| {
            assert_eq!(req.method, "GET");
            http_response(200, "OK", &[("X-Test", "yes")], b"hello world")
        });

        let resp = rusty_request::get(&server.url("/hello")).await.unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert!(resp.status().is_success());
        assert_eq!(resp.headers().get("x-test"), Some("yes"));
        assert_eq!(resp.text().unwrap(), "hello world");
    });
}

#[test]
fn post_json_body_round_trips() {
    run(async {
        let server = start_test_server(|req| {
            assert_eq!(req.method, "POST");
            assert_eq!(req.header("content-type"), Some("application/json"));
            let received = Json::from_json_str(std::str::from_utf8(&req.body).unwrap()).unwrap();
            let mut echoed = Json::default();
            echoed["you_sent"] = received;
            http_response(
                201,
                "Created",
                &[("Content-Type", "application/json")],
                echoed.to_json_string().as_bytes(),
            )
        });

        let mut body = Json::default();
        body["name"] = "Ada".into();
        body["age"] = 36.into();

        let resp = Client::new()
            .post(&server.url("/things"))
            .unwrap()
            .json(&body)
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 201);
        let json = resp.json().unwrap();
        assert_eq!(
            json.get("you_sent").unwrap().get("name").unwrap().as_str(),
            Some("Ada")
        );
        assert_eq!(
            json.get("you_sent").unwrap().get("age").unwrap().as_f64(),
            Some(36.0)
        );
    });
}

#[test]
fn multipart_upload_reaches_the_server_with_a_matching_boundary_and_parts() {
    run(async {
        let server = start_test_server(|req| {
            assert_eq!(req.method, "POST");
            let content_type = req.header("content-type").unwrap().to_string();
            assert!(content_type.starts_with("multipart/form-data; boundary="));
            let boundary = content_type
                .strip_prefix("multipart/form-data; boundary=")
                .unwrap();

            let body = String::from_utf8_lossy(&req.body);
            assert!(body.contains(&format!("--{boundary}\r\n")));
            assert!(
                body.contains("Content-Disposition: form-data; name=\"title\"\r\n\r\nMy Upload")
            );
            assert!(body.contains(
                "Content-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\n\
                 Content-Type: text/plain\r\n\r\nhello file"
            ));
            assert!(body.ends_with(&format!("--{boundary}--\r\n")));

            http_response(200, "OK", &[], b"ok")
        });

        let form = Multipart::new()
            .text("title", "My Upload")
            .file_with_content_type("file", "a.txt", "text/plain", b"hello file".to_vec());

        let resp = Client::new()
            .post(&server.url("/upload"))
            .unwrap()
            .multipart(form)
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn streaming_request_body_with_known_length_uses_content_length() {
    run(async {
        let payload = vec![b'x'; 20_000];
        let expected = payload.clone();
        let server = start_test_server(move |req| {
            assert_eq!(req.method, "POST");
            assert_eq!(req.header("content-length"), Some("20000"));
            assert!(req.header("transfer-encoding").is_none());
            assert_eq!(req.body, expected);
            http_response(200, "OK", &[], b"ok")
        });

        let data = payload.clone();
        let body = Body::streaming(Some(data.len() as u64), move || {
            MemoryReader::new(data.clone(), 777)
        });

        let resp = Client::new()
            .post(&server.url("/"))
            .unwrap()
            .body(body)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn streaming_request_body_with_unknown_length_uses_chunked_encoding() {
    run(async {
        let payload = vec![b'y'; 20_000];
        let expected = payload.clone();
        let server = start_test_server(move |req| {
            assert_eq!(req.method, "POST");
            assert_eq!(req.header("transfer-encoding"), Some("chunked"));
            assert!(req.header("content-length").is_none());
            assert_eq!(req.body, expected);
            http_response(200, "OK", &[], b"ok")
        });

        let data = payload.clone();
        let body = Body::streaming(None, move || MemoryReader::new(data.clone(), 777));

        let resp = Client::new()
            .post(&server.url("/"))
            .unwrap()
            .body(body)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn streaming_request_body_is_reopened_for_a_preserved_redirect_hop() {
    run(async {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_for_handler = calls.clone();
        let server = start_test_server(move |req| {
            assert_eq!(req.body, b"reopen me");
            if calls_for_handler.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                http_response(307, "Temporary Redirect", &[("Location", "/next")], b"")
            } else {
                http_response(200, "OK", &[], b"ok")
            }
        });

        let body = Body::streaming(Some(9), || MemoryReader::new(b"reopen me".to_vec(), 3));

        let resp = Client::new()
            .post(&server.url("/first"))
            .unwrap()
            .body(body)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    });
}

/// `head` then a final `200 OK` carrying `body`, written as one reply.
fn interim_then_final(interim: &[&str], body: &[u8]) -> Vec<u8> {
    let mut reply: Vec<u8> = interim
        .iter()
        .flat_map(|head| format!("{head}\r\n\r\n").into_bytes())
        .collect();
    reply.extend(http_response(200, "OK", &[], body));
    reply
}

#[test]
fn an_informational_response_before_the_final_one_is_skipped() {
    run(async {
        let server = start_test_server(|_req| {
            interim_then_final(
                &["HTTP/1.1 103 Early Hints\r\nLink: </a>; rel=preload"],
                b"final",
            )
        });

        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.text().unwrap(), "final");
    });
}

#[test]
fn several_informational_responses_are_skipped() {
    run(async {
        let server = start_test_server(|_req| {
            interim_then_final(
                &[
                    "HTTP/1.1 100 Continue",
                    "HTTP/1.1 103 Early Hints\r\nLink: </a>; rel=preload",
                    "HTTP/1.1 102 Processing",
                ],
                b"final",
            )
        });

        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.text().unwrap(), "final");
    });
}

#[test]
fn an_informational_response_does_not_hide_a_streamed_final_one() {
    run(async {
        let server = start_test_server(|_req| {
            interim_then_final(&["HTTP/1.1 103 Early Hints"], b"final streamed")
        });

        let mut resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send_streaming()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        let mut collected = Vec::new();
        while let Some(chunk) = resp.chunk().await.unwrap() {
            collected.extend_from_slice(&chunk);
        }
        assert_eq!(collected, b"final streamed");
    });
}

#[test]
fn endless_informational_responses_are_an_error() {
    run(async {
        let server = start_test_server(|_req| {
            let interim = vec!["HTTP/1.1 102 Processing"; 40];
            interim_then_final(&interim, b"never reached")
        });

        let err = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send()
            .await
            .unwrap_err();

        assert!(matches!(err, Error::InvalidResponse(_)), "{err:?}");
    });
}

#[test]
fn switching_protocols_is_the_final_response_not_an_interim_one() {
    run(async {
        let server = start_test_server(|_req| {
            b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: x\r\nConnection: Upgrade\r\n\r\n"
                .to_vec()
        });

        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 101);
    });
}

#[test]
fn send_streaming_reassembles_a_content_length_response() {
    run(async {
        let server =
            start_test_server(|_req| http_response(200, "OK", &[], b"hello streamed world"));

        let mut resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send_streaming()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        let mut collected = Vec::new();
        while let Some(chunk) = resp.chunk().await.unwrap() {
            collected.extend_from_slice(&chunk);
        }
        assert_eq!(collected, b"hello streamed world");
    });
}

#[test]
fn send_streaming_reassembles_a_chunked_response() {
    run(async {
        let server = start_test_server(|_req| {
            http_chunked_response(200, "OK", &[], &[b"hello, ", b"chunked ", b"world"])
        });

        let mut resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send_streaming()
            .await
            .unwrap();

        let mut collected = Vec::new();
        while let Some(chunk) = resp.chunk().await.unwrap() {
            collected.extend_from_slice(&chunk);
        }
        assert_eq!(collected, b"hello, chunked world");
    });
}

#[test]
fn send_streaming_reassembles_a_close_delimited_response() {
    run(async {
        let server = start_test_server(|_req| {
            b"HTTP/1.1 200 OK\r\nX-No-Length: true\r\n\r\nno content-length, no chunking".to_vec()
        });

        let mut resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send_streaming()
            .await
            .unwrap();

        let mut collected = Vec::new();
        while let Some(chunk) = resp.chunk().await.unwrap() {
            collected.extend_from_slice(&chunk);
        }
        assert_eq!(collected, b"no content-length, no chunking");
    });
}

#[test]
fn send_streaming_follows_redirects_to_the_final_hop() {
    run(async {
        let server = start_test_server(|req| {
            if req.target == "/start" {
                http_response(302, "Found", &[("Location", "/end")], b"")
            } else {
                http_response(200, "OK", &[], b"streamed after redirect")
            }
        });

        let mut resp = Client::new()
            .get(&server.url("/start"))
            .unwrap()
            .send_streaming()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.url().path, "/end");
        let mut collected = Vec::new();
        while let Some(chunk) = resp.chunk().await.unwrap() {
            collected.extend_from_slice(&chunk);
        }
        assert_eq!(collected, b"streamed after redirect");
    });
}

#[test]
fn query_params_are_appended_and_percent_encoded() {
    run(async {
        let server = start_test_server(|req| {
            assert_eq!(req.target, "/search?q=hello%20world&page=2");
            http_response(200, "OK", &[], b"ok")
        });

        let resp = Client::new()
            .get(&server.url("/search"))
            .unwrap()
            .query([("q", "hello world"), ("page", "2")])
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn custom_and_default_headers_are_sent() {
    run(async {
        let server = start_test_server(|req| {
            assert_eq!(req.header("x-api-key"), Some("secret"));
            assert!(req
                .header("user-agent")
                .unwrap()
                .starts_with("rusty_request/"));
            http_response(200, "OK", &[], b"")
        });

        let client = Client::builder()
            .default_header("X-Api-Key", "secret")
            .unwrap()
            .build();

        client.get(&server.url("/")).unwrap().send().await.unwrap();
    });
}

#[test]
fn no_user_agent_sends_none_unless_the_request_sets_one() {
    run(async {
        let server = start_test_server(|req| {
            let expected = req.header("x-expect").map(str::to_owned);
            assert_eq!(req.header("user-agent").map(str::to_owned), expected);
            http_response(200, "OK", &[], b"")
        });
        let client = Client::builder().no_user_agent().build();

        client.get(&server.url("/")).unwrap().send().await.unwrap();
        client
            .get(&server.url("/"))
            .unwrap()
            .header("User-Agent", "caller/1")
            .unwrap()
            .header("X-Expect", "caller/1")
            .unwrap()
            .send()
            .await
            .unwrap();
    });
}

/// The `Host` fields a request arrived with.
fn hosts(req: &common::TestRequest) -> Vec<String> {
    req.headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.clone())
        .collect()
}

#[test]
fn a_caller_set_host_replaces_the_one_from_the_url() {
    run(async {
        let server = start_test_server(|req| {
            let expected = req.header("x-expect").map(str::to_owned);
            let hosts = hosts(req);
            assert_eq!(hosts.len(), 1, "one Host field, got {hosts:?}");
            if let Some(expected) = expected {
                assert_eq!(hosts[0], expected);
            }
            http_response(200, "OK", &[], b"")
        });
        let client = Client::new();

        client.get(&server.url("/")).unwrap().send().await.unwrap();
        let resp = client
            .get(&server.url("/"))
            .unwrap()
            .header("Host", "virtual.example")
            .unwrap()
            .header("X-Expect", "virtual.example")
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn a_cross_origin_redirect_drops_a_caller_set_host() {
    run(async {
        let target = start_test_server(|req| {
            let hosts = hosts(req);
            assert_eq!(hosts.len(), 1, "one Host field, got {hosts:?}");
            assert_ne!(hosts[0], "virtual.example");
            http_response(200, "OK", &[], b"ok")
        });
        let target_url = target.url("/end");

        let entry = start_test_server(move |req| {
            assert_eq!(hosts(req), vec!["virtual.example".to_string()]);
            http_response(302, "Found", &[("Location", target_url.as_str())], b"")
        });

        let resp = Client::new()
            .get(&entry.url("/start"))
            .unwrap()
            .header("Host", "virtual.example")
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    });
}

async fn assert_method_round_trips(method: &str, builder: rusty_request::RequestBuilder) {
    let resp = builder.body("payload").send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(resp.text().unwrap(), method);
}

#[test]
fn put_patch_delete_reach_the_server_with_the_right_method() {
    run(async {
        let client = Client::new();

        let server = start_test_server(|req| {
            assert_eq!(req.method, "PUT");
            http_response(200, "OK", &[], b"PUT")
        });
        assert_method_round_trips("PUT", client.put(&server.url("/")).unwrap()).await;

        let server = start_test_server(|req| {
            assert_eq!(req.method, "PATCH");
            http_response(200, "OK", &[], b"PATCH")
        });
        assert_method_round_trips("PATCH", client.patch(&server.url("/")).unwrap()).await;

        let server = start_test_server(|req| {
            assert_eq!(req.method, "DELETE");
            http_response(200, "OK", &[], b"DELETE")
        });
        assert_method_round_trips("DELETE", client.delete(&server.url("/")).unwrap()).await;
    });
}

#[test]
fn head_request_never_reads_a_body_even_if_headers_claim_one() {
    run(async {
        let server = start_test_server(|req| {
            assert_eq!(req.method, "HEAD");
            // A real server sends the Content-Length a GET would have,
            // but zero actual body bytes, for HEAD. If the client
            // didn't special-case HEAD it would hang waiting for bytes
            // that never arrive.
            // No actual body bytes follow, even though Content-Length
            // claims 12345 -- exactly what a real server does for HEAD.
            b"HTTP/1.1 200 OK\r\nContent-Length: 12345\r\n\r\n".to_vec()
        });

        let resp = Client::new()
            .head(&server.url("/"))
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert!(resp.bytes().is_empty());
    });
}

#[test]
fn chunked_response_is_decoded() {
    run(async {
        let server = start_test_server(|_req| {
            http_chunked_response(200, "OK", &[], &[b"hello, ", b"chunked ", b"world"])
        });

        let resp = rusty_request::get(&server.url("/")).await.unwrap();
        assert_eq!(resp.text().unwrap(), "hello, chunked world");
    });
}

#[test]
fn close_delimited_body_without_content_length_is_read_to_eof() {
    run(async {
        let server = start_test_server(|_req| {
            b"HTTP/1.1 200 OK\r\nX-No-Length: true\r\n\r\nno content-length, no chunking".to_vec()
        });

        let resp = rusty_request::get(&server.url("/")).await.unwrap();
        assert_eq!(resp.text().unwrap(), "no content-length, no chunking");
    });
}

#[test]
fn error_for_status_rejects_4xx_and_5xx() {
    run(async {
        let server = start_test_server(|_req| http_response(404, "Not Found", &[], b"nope"));
        let resp = rusty_request::get(&server.url("/missing")).await.unwrap();
        assert!(resp.status().is_client_error());
        match resp.error_for_status() {
            Err(Error::Status(s)) => assert_eq!(s.as_u16(), 404),
            other => panic!("expected Error::Status(404), got {other:?}"),
        }
    });
}

#[test]
fn error_for_status_passes_through_2xx() {
    run(async {
        let server = start_test_server(|_req| http_response(200, "OK", &[], b"fine"));
        let resp = rusty_request::get(&server.url("/")).await.unwrap();
        let resp = resp.error_for_status().unwrap();
        assert_eq!(resp.text().unwrap(), "fine");
    });
}

#[test]
fn request_times_out_when_the_server_never_responds() {
    run(async {
        let listener = rusty_tokio::io::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        rusty_tokio::spawn(async move {
            // Accept and then simply never write a response. Keeping
            // `stream` alive (not dropping it immediately) matters:
            // dropping a socket with the client's already-written
            // request bytes still sitting unread in the receive buffer
            // makes the kernel send RST instead of a clean close, which
            // would surface as a spurious `ConnectionReset` on the
            // client instead of the timeout this test means to exercise.
            if let Ok((stream, _peer)) = listener.accept().await {
                rusty_tokio::time::sleep(Duration::from_secs(5)).await;
                drop(stream);
            }
        });

        let result = Client::new()
            .get(&format!("http://{addr}/"))
            .unwrap()
            .timeout(Duration::from_millis(100))
            .send()
            .await;

        match result {
            Err(Error::Timeout) => {}
            other => panic!("expected Error::Timeout, got {other:?}"),
        }
    });
}

#[test]
fn unrecognized_scheme_is_rejected_before_connecting() {
    // https:// used to be the scheme this test rejected -- now that TLS
    // support has landed, http:// and https:// both proceed (a real
    // https:// round trip is covered by tests/https.rs). A genuinely
    // unrecognized scheme is still rejected, at `Url::parse`, before any
    // network I/O -- as `Error::UnsupportedScheme` since the
    // rusty_http migration (previously `Error::InvalidUrl`):
    // `rusty_http::Url::parse` distinguishes a URL that's simply
    // malformed from one that parses fine but names a scheme this
    // crate doesn't support, which is the more precise description of
    // what happens here.
    run(async {
        let result = rusty_request::get("ftp://example.com/").await;
        assert!(matches!(result, Err(Error::UnsupportedScheme(_))));
    });
}

#[test]
fn invalid_url_is_rejected() {
    run(async {
        let result = rusty_request::get("not a url").await;
        assert!(matches!(result, Err(Error::InvalidUrl(_))));
    });
}

#[test]
fn request_level_basic_auth_sets_authorization_header() {
    run(async {
        let server = start_test_server(|req| {
            // "Aladdin:open sesame" -- the RFC 7617 example.
            assert_eq!(
                req.header("authorization"),
                Some("Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==")
            );
            http_response(200, "OK", &[], b"ok")
        });

        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .basic_auth("Aladdin", "open sesame")
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn request_level_bearer_auth_sets_authorization_header() {
    run(async {
        let server = start_test_server(|req| {
            assert_eq!(req.header("authorization"), Some("Bearer secret-token"));
            http_response(200, "OK", &[], b"ok")
        });

        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .bearer_auth("secret-token")
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn client_level_basic_auth_applies_to_every_request_but_request_level_overrides() {
    run(async {
        let server = start_test_server(|req| {
            let expected = if req.target == "/override" {
                "Basic Zm9vOmJhcg=="
            } else {
                "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
            };
            assert_eq!(req.header("authorization"), Some(expected));
            http_response(200, "OK", &[], b"ok")
        });

        let client = Client::builder()
            .basic_auth("Aladdin", "open sesame")
            .unwrap()
            .build();

        // Uses the client-level default.
        client.get(&server.url("/")).unwrap().send().await.unwrap();

        // A request-level basic_auth() overrides the client default.
        client
            .get(&server.url("/override"))
            .unwrap()
            .basic_auth("foo", "bar")
            .unwrap()
            .send()
            .await
            .unwrap();
    });
}

#[test]
fn client_level_bearer_auth_applies_to_every_request() {
    run(async {
        let server = start_test_server(|req| {
            assert_eq!(req.header("authorization"), Some("Bearer client-token"));
            http_response(200, "OK", &[], b"ok")
        });

        let client = Client::builder()
            .bearer_auth("client-token")
            .unwrap()
            .build();

        client.get(&server.url("/")).unwrap().send().await.unwrap();
        client
            .get(&server.url("/again"))
            .unwrap()
            .send()
            .await
            .unwrap();
    });
}

#[test]
fn redirect_301_get_is_followed() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/start" => http_response(301, "Moved Permanently", &[("Location", "/end")], b""),
            "/end" => http_response(200, "OK", &[], b"final"),
            other => panic!("unexpected request to {other}"),
        });

        let resp = rusty_request::get(&server.url("/start")).await.unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.text().unwrap(), "final");
        assert_eq!(resp.url().path, "/end");
    });
}

#[test]
fn redirect_303_downgrades_post_to_bodyless_get() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/start" => {
                assert_eq!(req.method, "POST");
                http_response(303, "See Other", &[("Location", "/end")], b"")
            }
            "/end" => {
                assert_eq!(req.method, "GET");
                assert!(req.body.is_empty());
                http_response(200, "OK", &[], b"ok")
            }
            other => panic!("unexpected request to {other}"),
        });

        let resp = Client::new()
            .post(&server.url("/start"))
            .unwrap()
            .body("original payload")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn redirect_301_downgrades_non_get_head_to_bodyless_get() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/start" => {
                assert_eq!(req.method, "POST");
                http_response(301, "Moved Permanently", &[("Location", "/end")], b"")
            }
            "/end" => {
                assert_eq!(req.method, "GET");
                assert!(req.body.is_empty());
                http_response(200, "OK", &[], b"ok")
            }
            other => panic!("unexpected request to {other}"),
        });

        Client::new()
            .post(&server.url("/start"))
            .unwrap()
            .body("payload")
            .send()
            .await
            .unwrap();
    });
}

#[test]
fn redirect_307_preserves_method_and_body() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/start" => {
                assert_eq!(req.method, "POST");
                http_response(307, "Temporary Redirect", &[("Location", "/end")], b"")
            }
            "/end" => {
                assert_eq!(req.method, "POST");
                assert_eq!(req.body, b"payload");
                http_response(200, "OK", &[], b"ok")
            }
            other => panic!("unexpected request to {other}"),
        });

        Client::new()
            .post(&server.url("/start"))
            .unwrap()
            .body("payload")
            .send()
            .await
            .unwrap();
    });
}

#[test]
fn too_many_redirects_returns_error() {
    run(async {
        let server =
            start_test_server(|_req| http_response(302, "Found", &[("Location", "/loop")], b""));

        let result = Client::new()
            .get(&server.url("/loop"))
            .unwrap()
            .max_redirects(3)
            .send()
            .await;

        match result {
            Err(Error::TooManyRedirects(3)) => {}
            other => panic!("expected Error::TooManyRedirects(3), got {other:?}"),
        }
    });
}

#[test]
fn no_redirects_returns_the_raw_3xx_response() {
    run(async {
        let server =
            start_test_server(|_req| http_response(302, "Found", &[("Location", "/end")], b""));

        let resp = Client::new()
            .get(&server.url("/start"))
            .unwrap()
            .no_redirects()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 302);
        assert_eq!(resp.headers().get("location"), Some("/end"));
    });
}

#[test]
fn cross_origin_redirect_strips_authorization_header() {
    run(async {
        let target = start_test_server(|req| {
            assert_eq!(req.header("authorization"), None);
            http_response(200, "OK", &[], b"ok")
        });
        let target_url = target.url("/end");

        let entry = start_test_server(move |req| {
            assert_eq!(
                req.header("authorization"),
                Some("Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==")
            );
            http_response(302, "Found", &[("Location", target_url.as_str())], b"")
        });

        let resp = Client::new()
            .get(&entry.url("/start"))
            .unwrap()
            .basic_auth("Aladdin", "open sesame")
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    });
}

/// Design review 3.3: a caller-set `Cookie` header used to survive a
/// cross-origin redirect (only `Authorization` was stripped), on both the
/// buffered and the streaming path. Same origin keeps it.
#[test]
fn cross_origin_redirect_strips_a_caller_cookie_on_both_send_paths() {
    run(async {
        for streaming in [false, true] {
            let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let log = seen.clone();
            let target = start_test_server(move |req| {
                log.lock()
                    .unwrap()
                    .push((req.target.clone(), req.header("cookie").map(str::to_string)));
                http_response(200, "OK", &[], b"ok")
            });
            let target_url = target.url("/end");
            let entry = start_test_server(move |req| match req.target.as_str() {
                "/start" => http_response(302, "Found", &[("Location", "/same")], b""),
                "/same" => {
                    assert_eq!(req.header("cookie"), Some("session=secret"));
                    http_response(302, "Found", &[("Location", target_url.as_str())], b"")
                }
                other => panic!("unexpected {other}"),
            });
            let request = Client::new()
                .get(&entry.url("/start"))
                .unwrap()
                .header("Cookie", "session=secret")
                .unwrap();
            let status = if streaming {
                request.send_streaming().await.unwrap().status()
            } else {
                request.send().await.unwrap().status()
            };
            assert_eq!(status.as_u16(), 200, "streaming={streaming}");
            assert_eq!(
                *seen.lock().unwrap(),
                vec![("/end".to_string(), None)],
                "streaming={streaming}"
            );
        }
    });
}

#[test]
fn cookie_set_on_one_request_is_sent_on_the_next_through_the_same_client() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/login" => http_response(200, "OK", &[("Set-Cookie", "session=abc123")], b""),
            "/profile" => {
                assert_eq!(req.header("cookie"), Some("session=abc123"));
                http_response(200, "OK", &[], b"")
            }
            other => panic!("unexpected request to {other}"),
        });

        let client = Client::new();
        client
            .get(&server.url("/login"))
            .unwrap()
            .send()
            .await
            .unwrap();
        client
            .get(&server.url("/profile"))
            .unwrap()
            .send()
            .await
            .unwrap();
    });
}

#[test]
fn cookies_are_not_shared_across_different_clients() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/login" => http_response(200, "OK", &[("Set-Cookie", "session=abc123")], b""),
            "/profile" => {
                assert_eq!(req.header("cookie"), None);
                http_response(200, "OK", &[], b"")
            }
            other => panic!("unexpected request to {other}"),
        });

        Client::new()
            .get(&server.url("/login"))
            .unwrap()
            .send()
            .await
            .unwrap();
        // A different `Client` -- a different session -- must not see
        // the first client's cookie.
        Client::new()
            .get(&server.url("/profile"))
            .unwrap()
            .send()
            .await
            .unwrap();
    });
}

#[test]
fn cookie_set_on_a_redirect_hop_is_sent_on_the_next_hop() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/start" => http_response(
                302,
                "Found",
                &[("Set-Cookie", "session=abc123"), ("Location", "/end")],
                b"",
            ),
            "/end" => {
                assert_eq!(req.header("cookie"), Some("session=abc123"));
                http_response(200, "OK", &[], b"ok")
            }
            other => panic!("unexpected request to {other}"),
        });

        let resp = rusty_request::get(&server.url("/start")).await.unwrap();
        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn no_cookie_store_disables_cookie_persistence() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/login" => http_response(200, "OK", &[("Set-Cookie", "session=abc123")], b""),
            "/profile" => {
                assert_eq!(req.header("cookie"), None);
                http_response(200, "OK", &[], b"")
            }
            other => panic!("unexpected request to {other}"),
        });

        let client = Client::builder().no_cookie_store().build();
        client
            .get(&server.url("/login"))
            .unwrap()
            .send()
            .await
            .unwrap();
        client
            .get(&server.url("/profile"))
            .unwrap()
            .send()
            .await
            .unwrap();
    });
}

#[test]
fn secure_cookie_is_never_sent_over_plain_http_end_to_end() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/login" => http_response(200, "OK", &[("Set-Cookie", "session=abc123; Secure")], b""),
            "/profile" => {
                assert_eq!(req.header("cookie"), None);
                http_response(200, "OK", &[], b"")
            }
            other => panic!("unexpected request to {other}"),
        });

        let client = Client::new();
        client
            .get(&server.url("/login"))
            .unwrap()
            .send()
            .await
            .unwrap();
        client
            .get(&server.url("/profile"))
            .unwrap()
            .send()
            .await
            .unwrap();
    });
}

#[test]
fn connection_is_reused_for_a_second_request_to_the_same_origin() {
    run(async {
        let server = start_test_server(|_req| http_response(200, "OK", &[], b"ok"));

        let client = Client::new();
        client.get(&server.url("/a")).unwrap().send().await.unwrap();
        client.get(&server.url("/b")).unwrap().send().await.unwrap();

        assert_eq!(server.connections_accepted(), 1);
    });
}

#[test]
fn connection_is_not_reused_when_response_says_close() {
    run(async {
        let server =
            start_test_server(|_req| http_response(200, "OK", &[("Connection", "close")], b"ok"));

        let client = Client::new();
        client.get(&server.url("/a")).unwrap().send().await.unwrap();
        client.get(&server.url("/b")).unwrap().send().await.unwrap();

        assert_eq!(server.connections_accepted(), 2);
    });
}

/// Makes two streaming GETs, reading the first one's body to its end
/// when `drain`, and returns how many connections the server accepted.
async fn two_streaming_gets(server: &common::TestServer, drain: bool) -> usize {
    let client = Client::new();
    let mut first = client
        .get(&server.url("/a"))
        .unwrap()
        .send_streaming()
        .await
        .unwrap();
    if drain {
        while first.chunk().await.unwrap().is_some() {}
    }
    drop(first);
    let mut second = client
        .get(&server.url("/b"))
        .unwrap()
        .send_streaming()
        .await
        .unwrap();
    while second.chunk().await.unwrap().is_some() {}
    server.connections_accepted()
}

#[test]
fn a_streamed_response_read_to_its_end_returns_its_connection_to_the_pool() {
    run(async {
        let server = start_test_server(|_req| http_response(200, "OK", &[], b"ok"));
        assert_eq!(two_streaming_gets(&server, true).await, 1);
        let server = start_test_server(|_req| http_chunked_response(200, "OK", &[], &[b"o", b"k"]));
        assert_eq!(two_streaming_gets(&server, true).await, 1, "chunked");
    });
}

#[test]
fn a_streamed_response_is_pooled_as_its_last_byte_arrives() {
    // A caller framing by `Content-Length` stops once it has every byte,
    // without asking for the end; and a bodiless answer has no bytes.
    run(async {
        let client = Client::new();
        let server = start_test_server(|req| match req.target.as_str() {
            "/empty" => http_response(204, "No Content", &[], b""),
            _ => http_response(200, "OK", &[], b"ok"),
        });
        let mut first = client
            .get(&server.url("/a"))
            .unwrap()
            .send_streaming()
            .await
            .unwrap();
        assert_eq!(first.chunk().await.unwrap().as_deref(), Some(&b"ok"[..]));
        drop(first);
        let empty = client
            .get(&server.url("/empty"))
            .unwrap()
            .send_streaming()
            .await
            .unwrap();
        drop(empty);
        client.get(&server.url("/b")).unwrap().send().await.unwrap();
        assert_eq!(server.connections_accepted(), 1);
    });
}

#[test]
fn a_streamed_response_dropped_early_or_closing_is_not_pooled() {
    run(async {
        let server = start_test_server(|_req| http_response(200, "OK", &[], b"ok"));
        assert_eq!(
            two_streaming_gets(&server, false).await,
            2,
            "dropped unread"
        );
        let server =
            start_test_server(|_req| http_response(200, "OK", &[("Connection", "close")], b"ok"));
        assert_eq!(two_streaming_gets(&server, true).await, 2, "server closes");
    });
}

#[test]
fn a_connection_switched_to_another_protocol_is_never_pooled() {
    run(async {
        // The server keeps each connection open after a 101 and would answer
        // a GET on it, so only the client's own rule keeps it out of the pool.
        let (addr, accepted) = start_upgrading_server();
        let url = |path: &str| format!("http://{addr}{path}");
        let client = Client::new();
        for streaming in [false, true] {
            let request = client.get(&url("/up")).unwrap();
            let status = if streaming {
                request.send_streaming().await.unwrap().status()
            } else {
                request.send().await.unwrap().status()
            };
            assert_eq!(status.as_u16(), 101);
            client.get(&url("/b")).unwrap().send().await.unwrap();
        }
        // Each upgrade on its own connection; each GET on a fresh one, the
        // second reusing the first GET's.
        assert_eq!(accepted.load(Ordering::SeqCst), 3);
    });
}

/// Answers `/up` with a bare 101 and anything else with 200, serving every
/// request on a connection until the client hangs up -- after a 101 too.
fn start_upgrading_server() -> (std::net::SocketAddr, Arc<AtomicUsize>) {
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let listener = rusty_tokio::io::TcpListener::from_std(std_listener).unwrap();
    let addr = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let accepted_in_task = accepted.clone();
    rusty_tokio::spawn(async move {
        while let Ok((stream, _peer)) = listener.accept().await {
            accepted_in_task.fetch_add(1, Ordering::SeqCst);
            rusty_tokio::spawn(async move {
                while let Ok(req) = common::read_request(&stream).await {
                    let response = if req.target == "/up" {
                        b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\n\
                          Upgrade: websocket\r\n\r\n"
                            .to_vec()
                    } else {
                        http_response(200, "OK", &[], b"ok")
                    };
                    if stream.write_all(&response).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    (addr, accepted)
}

#[test]
fn header_append_keeps_every_value() {
    run(async {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen_in_handler = seen.clone();
        let server = start_test_server(move |req| {
            let values = req
                .headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("x-hop"))
                .map(|(_, v)| v.clone());
            seen_in_handler.lock().unwrap().extend(values);
            http_response(200, "OK", &[], b"ok")
        });
        Client::new()
            .get(&server.url("/"))
            .unwrap()
            .header_append("x-hop", "a")
            .unwrap()
            .header_append("x-hop", "b")
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), ["a", "b"]);
    });
}

#[test]
fn a_refused_connection_is_a_connect_error() {
    run(async {
        // Bound and closed at once: nothing listens there now.
        let addr = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let err = Client::new()
            .get(&format!("http://{addr}/"))
            .unwrap()
            .send()
            .await
            .unwrap_err();
        assert!(err.is_connect(), "{err:?}");
        assert!(matches!(&err, Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused));
    });
}

#[test]
fn a_connection_refused_on_every_retry_is_a_connect_error() {
    run(async {
        let addr = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let err = Client::new()
            .post(&format!("http://{addr}/"))
            .unwrap()
            .retry(retry_posts_once())
            .send()
            .await
            .unwrap_err();
        assert!(err.is_connect(), "{err:?}");
    });
}

#[test]
fn a_refusal_after_a_delivered_attempt_is_not_a_connect_error() {
    run(async {
        // Answers one POST with 503, then stops listening, so the retry is
        // refused after the first attempt reached the server.
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let listener = rusty_tokio::io::TcpListener::from_std(std_listener).unwrap();
        let addr = listener.local_addr().unwrap();
        let posts = Arc::new(AtomicUsize::new(0));
        let posts_in_task = posts.clone();
        rusty_tokio::spawn(async move {
            let Ok((stream, _peer)) = listener.accept().await else {
                return;
            };
            drop(listener);
            if common::read_request(&stream).await.is_ok() {
                posts_in_task.fetch_add(1, Ordering::SeqCst);
                let close = [("Connection", "close")];
                let _ = stream
                    .write_all(&http_response(503, "Service Unavailable", &close, b""))
                    .await;
            }
        });
        let err = Client::new()
            .post(&format!("http://{addr}/"))
            .unwrap()
            .retry(retry_posts_once())
            .send()
            .await
            .unwrap_err();
        assert_eq!(posts.load(Ordering::SeqCst), 1);
        assert!(matches!(&err, Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused));
        assert!(!err.is_connect(), "{err:?}");
    });
}

/// Retries a POST once, on a 503 or an I/O error, after a pause long
/// enough for a test server to stop listening.
fn retry_posts_once() -> RetryPolicy {
    RetryPolicy::new(1)
        .backoff(Backoff::fixed(Duration::from_millis(50)))
        .retry_statuses([503])
        .retry_non_idempotent()
}

#[test]
fn no_pool_never_reuses_a_connection() {
    run(async {
        let server = start_test_server(|_req| http_response(200, "OK", &[], b"ok"));

        let client = Client::builder().no_pool().build();
        client.get(&server.url("/a")).unwrap().send().await.unwrap();
        client.get(&server.url("/b")).unwrap().send().await.unwrap();

        assert_eq!(server.connections_accepted(), 2);
    });
}

/// A server that serves exactly one request per accepted connection,
/// then hangs up on the next one as it arrives: the connection looks open
/// while it sits in the client's pool, and fails only once a request has
/// gone out on it -- the stale race no pool check can catch. Returns the
/// address and a count of accepted connections.
fn start_one_request_per_connection_server() -> (std::net::SocketAddr, Arc<AtomicUsize>) {
    start_one_request_server(true)
}

/// A server that serves one request per connection and then closes it
/// at once, as after a short keep-alive timeout, while the client still
/// holds it idle (`wait_for_next == false`); or only when the next
/// request arrives (`true`).
fn start_one_request_server(wait_for_next: bool) -> (std::net::SocketAddr, Arc<AtomicUsize>) {
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let listener = rusty_tokio::io::TcpListener::from_std(std_listener).unwrap();
    let addr = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let accepted_in_task = accepted.clone();
    rusty_tokio::spawn(async move {
        loop {
            let (stream, _peer) = match listener.accept().await {
                Ok(pair) => pair,
                Err(_) => break,
            };
            accepted_in_task.fetch_add(1, Ordering::SeqCst);
            rusty_tokio::spawn(async move {
                if let Ok(_req) = common::read_request(&stream).await {
                    let _ = stream
                        .write_all(&http_response(200, "OK", &[], b"ok"))
                        .await;
                }
                if wait_for_next {
                    let _ = common::read_request(&stream).await;
                }
                // `stream` drops here: the server hangs up.
            });
        }
    });
    (addr, accepted)
}

/// Makes one successful GET so the client pools a connection, then
/// waits long enough for the one-request server to have dropped it.
async fn pool_a_stale_connection(client: &Client, addr: std::net::SocketAddr) {
    let first = client
        .get(&format!("http://{addr}/a"))
        .unwrap()
        .send()
        .await
        .unwrap();
    assert_eq!(first.status().as_u16(), 200);
    rusty_tokio::time::sleep(Duration::from_millis(50)).await;
}

#[test]
fn a_pooled_connection_the_server_closed_while_idle_is_not_reused() {
    for streaming in [false, true] {
        run(async {
            let (addr, accepted) = start_one_request_server(false);
            let client = Client::new();
            pool_a_stale_connection(&client, addr).await;

            let request = client.get(&format!("http://{addr}/b")).unwrap();
            let status = if streaming {
                request.send_streaming().await.unwrap().status()
            } else {
                request.send().await.unwrap().status()
            };
            assert_eq!(status.as_u16(), 200, "streaming: {streaming}");
            assert_eq!(accepted.load(Ordering::SeqCst), 2, "a fresh connection");
        });
    }
}

#[test]
fn a_refused_redirect_target_is_not_a_connect_error() {
    // The first hop delivered the POST, so the request is not safe to send
    // again, however the next hop fails.
    for status in [303u16, 307] {
        for streaming in [false, true] {
            run(async {
                let refused = std::net::TcpListener::bind("127.0.0.1:0")
                    .unwrap()
                    .local_addr()
                    .unwrap();
                let posts = Arc::new(AtomicUsize::new(0));
                let counter = posts.clone();
                let location = format!("http://{refused}/next");
                let server = start_test_server(move |_req| {
                    counter.fetch_add(1, Ordering::SeqCst);
                    http_response(status, "Redirect", &[("Location", &location)], b"")
                });
                let request = Client::new()
                    .post(&server.url("/mutate"))
                    .unwrap()
                    .body("effect");
                let err = if streaming {
                    request.send_streaming().await.err().unwrap()
                } else {
                    request.send().await.unwrap_err()
                };
                assert!(
                    matches!(&err, Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused),
                    "{err:?}"
                );
                assert!(
                    !err.is_connect(),
                    "{status}, streaming {streaming}: {err:?}"
                );
                assert_eq!(posts.load(Ordering::SeqCst), 1);
            });
        }
    }
}

#[test]
fn stale_pooled_connection_is_an_error_without_a_retry_policy() {
    // The intentional behavior change: a request that lands on a pooled
    // connection the server already closed is not silently replayed on
    // a fresh connection (the request may already have reached the
    // server). With no retry policy, the I/O error is the caller's.
    run(async {
        let (addr, accepted) = start_one_request_per_connection_server();
        let client = Client::new();
        pool_a_stale_connection(&client, addr).await;

        let err = client
            .get(&format!("http://{addr}/b"))
            .unwrap()
            .send()
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Io(_)), "{err:?}");
        assert!(!err.is_connect(), "the request went out: {err:?}");
        assert_eq!(
            accepted.load(Ordering::SeqCst),
            1,
            "no fresh connection was dialed"
        );
    });
}

#[test]
fn stale_pooled_connection_is_retried_only_by_the_retry_policy() {
    run(async {
        let (addr, accepted) = start_one_request_per_connection_server();
        let client = Client::new();
        pool_a_stale_connection(&client, addr).await;

        let policy = RetryPolicy::new(1).backoff(Backoff::fixed(Duration::from_millis(1)));
        let second = client
            .get(&format!("http://{addr}/b"))
            .unwrap()
            .retry(policy)
            .send()
            .await
            .unwrap();
        assert_eq!(second.status().as_u16(), 200);
        assert_eq!(
            accepted.load(Ordering::SeqCst),
            2,
            "exactly one retry, on a fresh connection"
        );
    });
}

#[test]
fn send_streaming_never_replays_a_stale_pooled_connection() {
    // Streaming ignores the retry policy by design, and has no hidden
    // pool replay either: a stale pooled connection is the caller's
    // error even with a policy configured.
    run(async {
        let (addr, accepted) = start_one_request_per_connection_server();
        let client = Client::new();
        pool_a_stale_connection(&client, addr).await;

        let policy = RetryPolicy::new(3).backoff(Backoff::fixed(Duration::from_millis(1)));
        let result = client
            .get(&format!("http://{addr}/b"))
            .unwrap()
            .retry(policy)
            .send_streaming()
            .await;
        match result {
            Err(Error::Io(_)) => {}
            Err(other) => panic!("expected an I/O error, got {other:?}"),
            Ok(_) => panic!("expected an I/O error, got a streaming response"),
        }
        assert_eq!(accepted.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn stale_pooled_connection_stays_an_error_when_the_policy_forbids_it() {
    // A policy that exists but does not cover the failure is no license
    // to replay: no I/O retries, or a zero retry budget.
    run(async {
        for policy in [
            RetryPolicy::new(3)
                .backoff(Backoff::fixed(Duration::from_millis(1)))
                .no_io_retry(),
            RetryPolicy::new(0),
        ] {
            let (addr, accepted) = start_one_request_per_connection_server();
            let client = Client::new();
            pool_a_stale_connection(&client, addr).await;

            let err = client
                .get(&format!("http://{addr}/b"))
                .unwrap()
                .retry(policy)
                .send()
                .await
                .unwrap_err();
            assert!(matches!(err, Error::Io(_)), "{err:?}");
            assert_eq!(accepted.load(Ordering::SeqCst), 1);
        }
    });
}

/// A server that answers the first request on each connection and
/// keeps it alive, then reads the second request in full and hangs up
/// without answering. Returns the address and a count of requests read.
fn start_drop_second_request_server() -> (std::net::SocketAddr, Arc<AtomicUsize>) {
    let requests = Arc::new(AtomicUsize::new(0));
    let requests_in_task = requests.clone();
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let listener = rusty_tokio::io::TcpListener::from_std(std_listener).unwrap();
    let addr = listener.local_addr().unwrap();
    rusty_tokio::spawn(async move {
        loop {
            let (stream, _peer) = match listener.accept().await {
                Ok(pair) => pair,
                Err(_) => break,
            };
            let requests = requests_in_task.clone();
            rusty_tokio::spawn(async move {
                if common::read_request(&stream).await.is_err() {
                    return;
                }
                requests.fetch_add(1, Ordering::SeqCst);
                let _ = stream
                    .write_all(&http_response(200, "OK", &[], b"ok"))
                    .await;
                if common::read_request(&stream).await.is_ok() {
                    requests.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    });
    (addr, requests)
}

#[test]
fn post_the_peer_accepts_then_drops_is_never_resubmitted() {
    // The replay this change exists to prevent: the server reads the
    // whole second POST on the pooled connection and closes without
    // answering. The client must not send it a second time -- not
    // without a retry policy, and not with a default (idempotent-only)
    // one either.
    run(async {
        for policy in [
            None,
            Some(RetryPolicy::new(2).backoff(Backoff::fixed(Duration::from_millis(1)))),
        ] {
            let (addr, requests) = start_drop_second_request_server();
            let client = Client::new();
            let mut first = client
                .post(&format!("http://{addr}/a"))
                .unwrap()
                .body("one");
            if let Some(p) = policy.clone() {
                first = first.retry(p);
            }
            assert_eq!(first.send().await.unwrap().status().as_u16(), 200);

            let mut second = client
                .post(&format!("http://{addr}/b"))
                .unwrap()
                .body("two");
            if let Some(p) = policy {
                second = second.retry(p);
            }
            let err = second.send().await.unwrap_err();
            assert!(matches!(err, Error::Io(_)), "{err:?}");
            assert_eq!(
                requests.load(Ordering::SeqCst),
                2,
                "the dropped POST must reach the server exactly once"
            );
        }
    });
}

#[test]
fn post_the_peer_accepts_then_drops_is_resubmitted_only_by_explicit_opt_in() {
    // `retry_non_idempotent` is the one authority that may send the
    // dropped POST again: it goes out exactly once more, on a fresh
    // connection, through the retry loop.
    run(async {
        let (addr, requests) = start_drop_second_request_server();
        let policy = RetryPolicy::new(1)
            .backoff(Backoff::fixed(Duration::from_millis(1)))
            .retry_non_idempotent();
        let client = Client::builder().retry(policy).build();
        assert_eq!(
            client
                .post(&format!("http://{addr}/a"))
                .unwrap()
                .body("one")
                .send()
                .await
                .unwrap()
                .status()
                .as_u16(),
            200
        );
        let second = client
            .post(&format!("http://{addr}/b"))
            .unwrap()
            .body("two")
            .send()
            .await
            .unwrap();
        assert_eq!(second.status().as_u16(), 200);
        assert_eq!(requests.load(Ordering::SeqCst), 3);
    });
}

#[test]
fn retry_recovers_from_a_retryable_status_code() {
    run(async {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_handler = calls.clone();
        let server = start_test_server(move |_req| {
            if calls_for_handler.fetch_add(1, Ordering::SeqCst) == 0 {
                http_response(503, "Service Unavailable", &[], b"")
            } else {
                http_response(200, "OK", &[], b"ok")
            }
        });

        let policy = RetryPolicy::new(2).backoff(Backoff::fixed(Duration::from_millis(1)));
        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .retry(policy)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn retry_exhausts_and_returns_the_last_retryable_response() {
    run(async {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_handler = calls.clone();
        let server = start_test_server(move |_req| {
            calls_for_handler.fetch_add(1, Ordering::SeqCst);
            http_response(503, "Service Unavailable", &[], b"")
        });

        let policy = RetryPolicy::new(2).backoff(Backoff::fixed(Duration::from_millis(1)));
        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .retry(policy)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 503);
        // The first attempt plus 2 configured retries: 3 total.
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    });
}

#[test]
fn non_idempotent_requests_are_not_retried_by_default() {
    run(async {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_handler = calls.clone();
        let server = start_test_server(move |_req| {
            calls_for_handler.fetch_add(1, Ordering::SeqCst);
            http_response(503, "Service Unavailable", &[], b"")
        });

        let policy = RetryPolicy::new(3).backoff(Backoff::fixed(Duration::from_millis(1)));
        let resp = Client::new()
            .post(&server.url("/"))
            .unwrap()
            .retry(policy)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 503);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn retry_non_idempotent_opts_a_post_into_retrying() {
    run(async {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_handler = calls.clone();
        let server = start_test_server(move |_req| {
            if calls_for_handler.fetch_add(1, Ordering::SeqCst) == 0 {
                http_response(503, "Service Unavailable", &[], b"")
            } else {
                http_response(200, "OK", &[], b"ok")
            }
        });

        let policy = RetryPolicy::new(2)
            .backoff(Backoff::fixed(Duration::from_millis(1)))
            .retry_non_idempotent();
        let resp = Client::new()
            .post(&server.url("/"))
            .unwrap()
            .retry(policy)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn no_retry_policy_never_retries() {
    run(async {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_handler = calls.clone();
        let server = start_test_server(move |_req| {
            calls_for_handler.fetch_add(1, Ordering::SeqCst);
            http_response(503, "Service Unavailable", &[], b"")
        });

        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 503);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn connection_refused_is_retried_on_a_fresh_connection() {
    run(async {
        // Bind to grab an ephemeral port, then immediately drop the
        // listener -- the first connection attempt against it fails
        // with "connection refused". A delayed task rebinds the exact
        // same port a little later and serves one request, so the
        // retry (not the original attempt) is what actually succeeds.
        let listener = rusty_tokio::io::TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);

        rusty_tokio::spawn(async move {
            rusty_tokio::time::sleep(Duration::from_millis(20)).await;
            let listener = rusty_tokio::io::TcpListener::bind(addr).await.unwrap();
            if let Ok((stream, _peer)) = listener.accept().await {
                if let Ok(_req) = common::read_request(&stream).await {
                    let _ = stream
                        .write_all(&http_response(200, "OK", &[], b"ok"))
                        .await;
                }
            }
        });

        let policy = RetryPolicy::new(1).backoff(Backoff::fixed(Duration::from_millis(60)));
        let resp = Client::new()
            .get(&format!("http://{addr}/"))
            .unwrap()
            .retry(policy)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
    });
}

#[test]
fn retry_respects_the_retry_after_header() {
    run(async {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_handler = calls.clone();
        let server = start_test_server(move |_req| {
            if calls_for_handler.fetch_add(1, Ordering::SeqCst) == 0 {
                http_response(503, "Service Unavailable", &[("Retry-After", "1")], b"")
            } else {
                http_response(200, "OK", &[], b"ok")
            }
        });

        // The policy's own backoff would retry near-instantly; a
        // 1-second `Retry-After` should override it and make the whole
        // call take at least ~1s.
        let policy = RetryPolicy::new(1).backoff(Backoff::fixed(Duration::from_millis(1)));
        let start = std::time::Instant::now();
        let resp = Client::new()
            .get(&server.url("/"))
            .unwrap()
            .retry(policy)
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        assert!(start.elapsed() >= Duration::from_millis(900));
    });
}

#[test]
fn proxy_routes_the_connection_and_sends_an_absolute_form_target() {
    run(async {
        // The target host is deliberately unresolvable via real DNS --
        // the request only succeeds at all if the client routed the
        // connection to the proxy instead of trying to resolve/connect
        // to the target directly.
        let proxy = start_test_server(|req| {
            assert_eq!(req.target, "http://internal.example.test/data?x=1");
            assert_eq!(req.header("host"), Some("internal.example.test"));
            http_response(200, "OK", &[], b"via proxy")
        });

        let client = Client::builder().proxy(&proxy.url("")).unwrap().build();
        let resp = client
            .get("http://internal.example.test/data?x=1")
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(resp.text().unwrap(), "via proxy");
    });
}

/// Each request's method and `Proxy-Authorization`, as a proxy saw them.
type Seen = Arc<std::sync::Mutex<Vec<(String, Option<String>)>>>;

/// A proxy that records each request's `Proxy-Authorization` and answers
/// `407`, so neither a forward nor a `CONNECT` goes any further.
fn start_recording_proxy() -> (common::TestServer, Seen) {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = seen.clone();
    let proxy = start_test_server(move |req| {
        let authorization = req.header("proxy-authorization").map(str::to_string);
        record
            .lock()
            .unwrap()
            .push((req.method.clone(), authorization));
        http_response(407, "Proxy Authentication Required", &[], b"")
    });
    (proxy, seen)
}

#[test]
fn proxy_credentials_are_sent_on_a_forwarded_request() {
    run(async {
        let (proxy, seen) = start_recording_proxy();
        let url = format!("http://user:pass@{}", proxy.addr);
        let client = Client::builder().proxy(&url).unwrap().build();
        let resp = client
            .get("http://internal.example.test/")
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status().as_u16(), 407);
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            [("GET".to_string(), Some("Basic dXNlcjpwYXNz".to_string()))]
        );
    });
}

#[test]
fn proxy_credentials_are_sent_on_the_connect() {
    run(async {
        let (proxy, seen) = start_recording_proxy();
        let url = format!("http://user:pass@{}", proxy.addr);
        let client = Client::builder().proxy(&url).unwrap().build();
        let err = client
            .get("https://internal.example.test/")
            .unwrap()
            .send()
            .await
            .unwrap_err();

        assert!(matches!(err, Error::ProxyConnectFailed(_)), "{err:?}");
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            [(
                "CONNECT".to_string(),
                Some("Basic dXNlcjpwYXNz".to_string())
            )]
        );
    });
}

#[test]
fn a_proxy_without_credentials_sends_no_proxy_authorization() {
    run(async {
        let (proxy, seen) = start_recording_proxy();
        let client = Client::builder().proxy(&proxy.url("")).unwrap().build();
        let _ = client
            .get("http://internal.example.test/")
            .unwrap()
            .send()
            .await;

        assert_eq!(seen.lock().unwrap().clone(), [("GET".to_string(), None)]);
    });
}

#[test]
fn proxy_bypass_connects_directly_for_matching_hosts() {
    run(async {
        let origin = start_test_server(|req| {
            // Origin-form, not absolute-form -- proves this request went
            // straight to the origin rather than through the proxy.
            assert_eq!(req.target, "/direct");
            http_response(200, "OK", &[], b"direct")
        });
        let proxy = start_test_server(|_req| http_response(200, "OK", &[], b"via proxy"));

        let client = Client::builder()
            .proxy(&proxy.url(""))
            .unwrap()
            .proxy_bypass(["127.0.0.1"])
            .build();

        let resp = client
            .get(&origin.url("/direct"))
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.text().unwrap(), "direct");
        assert_eq!(proxy.connections_accepted(), 0);
        assert_eq!(origin.connections_accepted(), 1);
    });
}

#[test]
fn proxy_bypass_star_disables_proxying_entirely() {
    run(async {
        let origin = start_test_server(|_req| http_response(200, "OK", &[], b"direct"));
        let proxy = start_test_server(|_req| http_response(200, "OK", &[], b"via proxy"));

        let client = Client::builder()
            .proxy(&proxy.url(""))
            .unwrap()
            .proxy_bypass(["*"])
            .build();

        client.get(&origin.url("/")).unwrap().send().await.unwrap();

        assert_eq!(proxy.connections_accepted(), 0);
        assert_eq!(origin.connections_accepted(), 1);
    });
}

#[test]
fn no_proxy_disables_a_previously_configured_proxy() {
    run(async {
        let origin = start_test_server(|_req| http_response(200, "OK", &[], b"direct"));
        let proxy = start_test_server(|_req| http_response(200, "OK", &[], b"via proxy"));

        let client = Client::builder()
            .proxy(&proxy.url(""))
            .unwrap()
            .no_proxy()
            .build();

        client.get(&origin.url("/")).unwrap().send().await.unwrap();

        assert_eq!(proxy.connections_accepted(), 0);
        assert_eq!(origin.connections_accepted(), 1);
    });
}

#[test]
fn request_level_proxy_overrides_the_client_default() {
    run(async {
        let client_proxy = start_test_server(|_req| http_response(200, "OK", &[], b"client proxy"));
        let request_proxy =
            start_test_server(|_req| http_response(200, "OK", &[], b"request proxy"));

        let client = Client::builder()
            .proxy(&client_proxy.url(""))
            .unwrap()
            .build();

        let resp = client
            .get("http://some.unresolvable.example/")
            .unwrap()
            .proxy(&request_proxy.url(""))
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(resp.text().unwrap(), "request proxy");
        assert_eq!(client_proxy.connections_accepted(), 0);
        assert_eq!(request_proxy.connections_accepted(), 1);
    });
}

#[test]
fn proxy_connection_is_reused_across_different_origins() {
    run(async {
        let proxy = start_test_server(|_req| http_response(200, "OK", &[], b"ok"));
        let client = Client::builder().proxy(&proxy.url("")).unwrap().build();

        client
            .get("http://first.unresolvable.example/")
            .unwrap()
            .send()
            .await
            .unwrap();
        client
            .get("http://second.unresolvable.example/")
            .unwrap()
            .send()
            .await
            .unwrap();

        // One persistent connection to the proxy served both (different)
        // origins -- correct for plain forward-proxying, unlike a direct
        // connection pool which is keyed per-origin.
        assert_eq!(proxy.connections_accepted(), 1);
    });
}

// --- Response body limit -------------------------------------------------
//
// `max_response_body_len` raises (or lowers) the cap on a buffered response
// body for one client; the default stays rusty_http's 1 MiB.

const MIB: usize = 1 << 20;

fn is_body_too_large(err: &Error) -> bool {
    matches!(err, Error::InvalidResponse(m) if m.contains("maximum allowed size"))
}

#[test]
fn the_default_client_refuses_a_response_body_over_one_mib() {
    run(async {
        let server = start_test_server(|req| {
            let size = if req.target == "/over" { MIB + 1 } else { MIB };
            http_response(200, "OK", &[], &vec![b'x'; size])
        });

        let err = rusty_request::get(&server.url("/over")).await.unwrap_err();
        assert!(is_body_too_large(&err), "{err:?}");

        let resp = rusty_request::get(&server.url("/at")).await.unwrap();
        assert_eq!(resp.bytes().len(), MIB);
    });
}

#[test]
fn a_raised_limit_reads_a_larger_body_with_either_framing() {
    run(async {
        let server = start_test_server(|req| {
            let body = vec![b'y'; MIB + MIB / 2];
            if req.target == "/chunked" {
                http_chunked_response(200, "OK", &[], &[&body])
            } else {
                http_response(200, "OK", &[], &body)
            }
        });

        let client = Client::builder()
            .max_response_body_len(2 * MIB as u64)
            .build();
        for path in ["/length", "/chunked"] {
            let resp = client.get(&server.url(path)).unwrap().send().await.unwrap();
            assert_eq!(resp.bytes().len(), MIB + MIB / 2, "{path}");
        }

        // The same bodies are still refused by a client that kept the default.
        for path in ["/length", "/chunked"] {
            let err = Client::new().get(&server.url(path)).unwrap().send().await;
            assert!(is_body_too_large(&err.unwrap_err()), "{path}");
        }
    });
}

#[test]
fn the_limit_is_exact_in_both_directions() {
    run(async {
        let server = start_test_server(|req| {
            let size: usize = req.target.trim_start_matches('/').parse().unwrap();
            http_response(200, "OK", &[], &vec![b'z'; size])
        });

        // A lowered limit applies: 10 bytes pass, 11 do not.
        let small = Client::builder().max_response_body_len(10).build();
        let at = small.get(&server.url("/10")).unwrap().send().await.unwrap();
        assert_eq!(at.bytes().len(), 10);
        let err = small.get(&server.url("/11")).unwrap().send().await;
        assert!(is_body_too_large(&err.unwrap_err()));

        // A raised one is exact too, not rounded up to the old cap.
        let limit = MIB + 100;
        let big = Client::builder()
            .max_response_body_len(limit as u64)
            .build();
        let at = big
            .get(&server.url(&format!("/{limit}")))
            .unwrap()
            .send()
            .await;
        assert_eq!(at.unwrap().bytes().len(), limit);
        let over = big
            .get(&server.url(&format!("/{}", limit + 1)))
            .unwrap()
            .send()
            .await;
        assert!(is_body_too_large(&over.unwrap_err()));
    });
}

#[test]
fn the_limit_applies_to_the_final_response_of_a_redirect_chain() {
    run(async {
        let server = start_test_server(|req| match req.target.as_str() {
            "/start" => http_response(302, "Found", &[("Location", "/end")], b""),
            "/end" => http_response(200, "OK", &[], &vec![b'r'; MIB + 1]),
            other => panic!("unexpected request to {other}"),
        });

        let client = Client::builder()
            .max_response_body_len(2 * MIB as u64)
            .build();
        let resp = client
            .get(&server.url("/start"))
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(resp.url().path, "/end");
        assert_eq!(resp.bytes().len(), MIB + 1);

        let err = Client::new()
            .get(&server.url("/start"))
            .unwrap()
            .send()
            .await;
        assert!(is_body_too_large(&err.unwrap_err()));
    });
}

#[test]
fn the_limit_survives_a_retry() {
    run(async {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_handler = calls.clone();
        let server = start_test_server(move |_req| {
            if calls_for_handler.fetch_add(1, Ordering::SeqCst) == 0 {
                http_response(503, "Service Unavailable", &[], b"")
            } else {
                http_response(200, "OK", &[], &vec![b'k'; MIB + 1])
            }
        });

        let policy = RetryPolicy::new(2).backoff(Backoff::fixed(Duration::from_millis(1)));
        let client = Client::builder()
            .max_response_body_len(2 * MIB as u64)
            .build();
        let resp = client
            .get(&server.url("/"))
            .unwrap()
            .retry(policy)
            .send()
            .await
            .unwrap();

        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(resp.bytes().len(), MIB + 1);
    });
}

#[test]
fn resolve_to_addrs_connects_to_the_pinned_address_without_dns() {
    run(async {
        let server = start_test_server(|_| http_response(200, "OK", &[], b"pinned"));
        let url = server.url("/");
        let port: u16 = url
            .rsplit(':')
            .next()
            .unwrap()
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        // `.invalid` never resolves, so only the pin can make this connect.
        let client = Client::builder()
            .resolve_to_addrs("Pinned.Invalid", &["127.0.0.1:0".parse().unwrap()])
            .build();
        let resp = client
            .get(&format!("http://pinned.invalid:{port}/"))
            .unwrap()
            .send()
            .await
            .unwrap();
        assert_eq!(resp.text().unwrap(), "pinned");
    });
}
