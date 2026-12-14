use rusty_stream::sse::{events, Event};
use rusty_stream::stream::iter;
use rusty_stream::StreamExt;

type Chunk = Result<Vec<u8>, &'static str>;

fn ev(event: &str, data: &str, id: &str, retry: Option<u64>) -> Event {
    Event {
        event: event.into(),
        data: data.into(),
        id: id.into(),
        retry,
    }
}

async fn decode(chunks: Vec<Vec<u8>>) -> Vec<Event> {
    let s = iter(chunks.into_iter().map(Ok::<_, &'static str>));
    events(s).map(|r| r.unwrap()).collect().await
}

/// Splits `input` into chunks of `n` bytes.
fn split(input: &[u8], n: usize) -> Vec<Vec<u8>> {
    input.chunks(n).map(<[u8]>::to_vec).collect()
}

const SAMPLE: &str = "\u{feff}: hi\r\nevent: add\r\ndata: 1\r\ndata: héllo ✓\r\nid: 7\r\n\r\n\
data\n\ndata:x\rretry: 250\r\r\
id: 9\n\n\
data: tail\n\nevent: lost\ndata: cut";

fn expected() -> Vec<Event> {
    vec![
        ev("add", "1\nhéllo ✓", "7", None),
        ev("message", "", "7", None),
        ev("message", "x", "7", Some(250)),
        ev("message", "tail", "9", None),
    ]
}

#[rusty_tokio::test]
async fn spec_cases_whole_body() {
    assert_eq!(decode(vec![SAMPLE.as_bytes().to_vec()]).await, expected());
}

#[rusty_tokio::test]
async fn every_chunk_size_down_to_one_byte() {
    for n in 1..=SAMPLE.len() {
        assert_eq!(
            decode(split(SAMPLE.as_bytes(), n)).await,
            expected(),
            "chunk size {n}"
        );
    }
}

#[rusty_tokio::test]
async fn crlf_split_between_chunks_is_one_line_end() {
    let got = decode(vec![
        b"data: a\r".to_vec(),
        b"\n\r".to_vec(),
        b"\ndata: b\n\n".to_vec(),
    ])
    .await;
    assert_eq!(
        got,
        vec![ev("message", "a", "", None), ev("message", "b", "", None)]
    );
}

#[rusty_tokio::test]
async fn no_data_lines_drops_event_and_bad_fields_are_ignored() {
    let got = decode(vec![
        b"event: x\n\nretry: 1x\nid: a\0b\nunknown: 1\ndata: ok\n\n".to_vec(),
    ])
    .await;
    assert_eq!(got, vec![ev("message", "ok", "", None)]);
}

#[rusty_tokio::test]
async fn only_one_leading_space_is_stripped() {
    let got = decode(vec![b"data:  two\ndata\n\n".to_vec()]).await;
    assert_eq!(got, vec![ev("message", " two\n", "", None)]);
}

#[rusty_tokio::test]
async fn invalid_utf8_is_replaced_not_fatal() {
    let got = decode(vec![b"data: a\xffb\n\n".to_vec()]).await;
    assert_eq!(got, vec![ev("message", "a\u{fffd}b", "", None)]);
}

#[rusty_tokio::test]
async fn transport_error_is_yielded_then_ends() {
    let chunks: Vec<Chunk> = vec![
        Ok(b"data: a\n\ndata: b\n".to_vec()),
        Err("boom"),
        Ok(b"\n".to_vec()),
    ];
    let got: Vec<_> = events(iter(chunks)).collect().await;
    assert_eq!(got, vec![Ok(ev("message", "a", "", None)), Err("boom")]);
}

#[test]
fn parser_stops_at_the_first_event_so_output_stays_bounded() {
    use rusty_stream::sse::Parser;
    // A large persistent id, then many tiny events in one chunk: each poll
    // must consume only up to the next event, never queue them all.
    let mut input = format!("id: {}\n\n", "x".repeat(1 << 20)).into_bytes();
    input.extend(b"data\n\n".repeat(1000));
    let mut rest = &input[..];
    let mut p = Parser::new();
    // The id-only block dispatches nothing; the first event is the first `data`.
    let first = p.next_event(&mut rest).expect("event");
    assert_eq!(first.id.len(), 1 << 20);
    assert_eq!(rest.len(), 999 * b"data\n\n".len());
    let mut taken = 0;
    while taken < 3 {
        let before = rest.len();
        let e = p.next_event(&mut rest).expect("event");
        assert_eq!(e.id.len(), 1 << 20);
        assert_eq!(before - rest.len(), b"data\n\n".len());
        taken += 1;
    }
    assert_eq!(rest.len(), 996 * b"data\n\n".len());
}

#[rusty_tokio::test]
async fn retry_only_block_is_dropped_but_retry_with_data_is_exposed() {
    let got = decode(vec![
        b"retry: 5\n\ndata: a\n\nretry: 7\ndata: b\n\ndata: c\n\n".to_vec(),
    ])
    .await;
    assert_eq!(
        got,
        vec![
            ev("message", "a", "", None),
            ev("message", "b", "", Some(7)),
            ev("message", "c", "", None),
        ]
    );
}
