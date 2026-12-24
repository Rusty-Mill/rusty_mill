//! Test probe for `rb_rlbot_launch`; not a product binary.
//!
//! `probe env <file>` writes `RLBOT_SERVER_PORT`, `RLBOT_AGENT_ID` and the working directory to
//! `<file>`; `probe exit <code>` exits with `code`; `probe sleep` waits until killed.
use std::{env, fs, process::ExitCode, thread, time::Duration};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["env", file] => {
            let var = |k| env::var(k).unwrap_or_default();
            let cwd = env::current_dir().unwrap_or_default();
            let text = format!(
                "{}\n{}\n{}\n{}\n",
                var("RLBOT_SERVER_PORT"),
                var("RLBOT_AGENT_ID"),
                cwd.display(),
                var("PROBE_EXTRA")
            );
            match fs::write(file, text) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::from(2),
            }
        }
        ["exit", code] => ExitCode::from(code.parse::<u8>().unwrap_or(1)),
        ["sleep"] => loop {
            thread::sleep(Duration::from_secs(1));
        },
        _ => ExitCode::from(64),
    }
}
