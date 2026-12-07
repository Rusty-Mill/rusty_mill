// TEMP e2e helper (not committed): share SESSION with CLIENT and hold the connection.
use rusty_mux_core::{ClientId, SessionId};
use rusty_mux_proto::{Features, Message, decode, encode};
use rusty_uuid::Uuid;
use std::{io::{Read, Write}, os::unix::net::UnixStream, time::Duration};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut s = UnixStream::connect(&a[1]).unwrap();
    let hello = Message::Hello { features: Features::CHECKPOINT_V6.union(Features::SHARING), resume: None, takeover: None, version: None, lazy_images: false };
    s.write_all(&encode(&hello).unwrap()).unwrap();
    let until = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64 + 600_000;
    let m = Message::ShareSession { req: 1, session: SessionId::from_uuid(a[2].parse::<Uuid>().unwrap()), client: ClientId::from_uuid(a[3].parse::<Uuid>().unwrap()), until };
    s.write_all(&encode(&m).unwrap()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(40))).unwrap();
    let mut buf = Vec::new(); let mut tmp = [0u8; 4096];
    loop {
        let n = s.read(&mut tmp).unwrap_or(0);
        if n == 0 { break; }
        buf.extend_from_slice(&tmp[..n]);
        while let Some((m, used)) = decode(&buf).unwrap() { eprintln!("{:?}", format!("{m:?}").chars().take(100).collect::<String>()); buf.drain(..used); }
    }
}
