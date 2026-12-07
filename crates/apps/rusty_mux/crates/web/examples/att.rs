use rusty_mux_core::BlockId;
use rusty_mux_proto::{Features, Message, decode, encode};
use rusty_uuid::Uuid;
use std::{io::{Read, Write}, os::unix::net::UnixStream, time::Duration};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut s = UnixStream::connect(&a[1]).unwrap();
    let hello = Message::Hello { features: Features::CHECKPOINT_V6, resume: None, takeover: None, version: None, lazy_images: false };
    s.write_all(&encode(&hello).unwrap()).unwrap();
    s.write_all(&encode(&Message::Attach { req: 1, block: BlockId::from_uuid(a[2].parse::<Uuid>().unwrap()) }).unwrap()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut buf = Vec::new(); let mut tmp = [0u8; 65536];
    loop {
        let n = s.read(&mut tmp).unwrap_or(0);
        if n == 0 { break; }
        buf.extend_from_slice(&tmp[..n]);
        while let Some((m, used)) = decode(&buf).unwrap() { eprintln!("{}", format!("{m:?}").chars().take(110).collect::<String>()); buf.drain(..used); }
    }
}
