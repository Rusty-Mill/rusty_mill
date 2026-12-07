//! The sample block plugin: a counter. It draws its count, `counter.add`
//! changes it, `counter.get` reads it, and typing `+` or `-` moves it.

use rusty_mux_block::{Describe, Error, Method, Out, Param, Plugin, Ty, run};

#[derive(Default)]
struct Counter {
    count: i64,
}

impl Counter {
    fn show(&self, out: &mut Out<'_>) -> Result<(), Error> {
        out.draw(format!("\x1b[H\x1b[2Jcount: {}", self.count).as_bytes())?;
        out.event("changed", &self.count.to_string())
    }
}

impl Plugin for Counter {
    fn describe(&self) -> Describe {
        Describe {
            ty: "counter".into(),
            title: "Counter".into(),
            methods: vec![
                Method {
                    name: "add".into(),
                    doc: "Add to the count and return it.".into(),
                    params: vec![Param {
                        name: "n".into(),
                        ty: Ty::Int,
                        required: true,
                        doc: "How much to add; may be negative.".into(),
                    }],
                },
                Method {
                    name: "get".into(),
                    doc: "Return the count.".into(),
                    params: vec![],
                },
            ],
            events: vec!["changed".into()],
        }
    }

    fn start(&mut self, out: &mut Out<'_>, _: u16, _: u16, _: bool) -> Result<(), Error> {
        self.show(out)
    }

    fn call(
        &mut self,
        out: &mut Out<'_>,
        method: &str,
        args: &[(String, String)],
    ) -> Result<String, String> {
        match method {
            "get" => Ok(self.count.to_string()),
            "add" => {
                let n = args
                    .iter()
                    .find(|(k, _)| k == "n")
                    .ok_or("add needs `n`")?
                    .1
                    .parse::<i64>()
                    .map_err(|e| format!("n: {e}"))?;
                self.count = self.count.checked_add(n).ok_or("the count overflows")?;
                self.show(out).map_err(|e| e.to_string())?;
                Ok(self.count.to_string())
            }
            other => Err(format!("no method `{other}`")),
        }
    }

    fn input(&mut self, out: &mut Out<'_>, bytes: &[u8]) -> Result<(), Error> {
        for b in bytes {
            match b {
                b'+' => self.count = self.count.saturating_add(1),
                b'-' => self.count = self.count.saturating_sub(1),
                _ => {}
            }
        }
        self.show(out)
    }
}

fn main() -> std::process::ExitCode {
    match run(&mut Counter::default()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rusty-mux-block-counter: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
