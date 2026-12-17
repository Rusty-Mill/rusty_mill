//! `rusty_render_consumer [out.ppm]`: render the gallery, print its fingerprint.

use std::{env, fs, process::ExitCode};

fn main() -> ExitCode {
    let (_, pixmap) = match rusty_render_consumer::render() {
        Ok(r) => r,
        Err(e) => return fail(e),
    };
    let (w, h, hash) = pixmap.fingerprint();
    println!("gallery {w}x{h} fingerprint {hash:016x}");
    match env::args()
        .nth(1)
        .map(|p| fs::write(p, rusty_render_consumer::ppm(&pixmap)))
    {
        Some(Err(e)) => fail(&e.to_string()),
        _ => ExitCode::SUCCESS,
    }
}

fn fail(e: &str) -> ExitCode {
    eprintln!("error: {e}");
    ExitCode::FAILURE
}
