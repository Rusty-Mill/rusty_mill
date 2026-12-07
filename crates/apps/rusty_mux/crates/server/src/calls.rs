//! The recent API calls (C67): a bounded ring a client reads for diagnostics.
//! It holds the method's name, the caller's principal, when it came, how
//! long it took and how it ended, never a body or terminal text. The
//! security record is the audit log (C23); this is a debugging aid and
//! forgets the oldest call when it is full.

use std::collections::VecDeque;
use std::fmt::{self, Write};

/// One call: everything the ring keeps of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Unix ms the request arrived.
    pub at_ms: u64,
    /// The caller's principal id, such as `uid:1000`.
    pub who: String,
    /// The request's kind, such as `Split`.
    pub method: String,
    /// `ok`, `refused` or the refusal's code.
    pub result: &'static str,
    /// Microseconds from arrival to the reply being queued.
    pub micros: u64,
}

/// The newest calls, at most `cap` of them; a `cap` of 0 keeps none.
#[derive(Debug)]
pub struct CallLog {
    cap: usize,
    calls: VecDeque<Call>,
}

impl CallLog {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            calls: VecDeque::new(),
        }
    }

    /// Keeps `call` and drops the oldest if the ring is full.
    pub fn push(&mut self, call: Call) {
        if self.cap == 0 {
            return;
        }
        if self.calls.len() == self.cap {
            self.calls.pop_front();
        }
        self.calls.push_back(call);
    }

    /// One line a call, oldest first: `AT_MS WHO METHOD RESULT MICROS`.
    pub fn render(&self) -> String {
        self.calls.iter().fold(String::new(), |mut out, c| {
            let _ = writeln!(out, "{c}");
            out
        })
    }
}

impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} {} {} {}us",
            self.at_ms, self.who, self.method, self.result, self.micros
        )
    }
}

/// The variant name of a request's `Debug` form, without formatting its
/// fields: the sink refuses the first character past the name.
pub fn kind_of(message: &impl fmt::Debug) -> String {
    struct Name(String);
    impl Write for Name {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            for c in s.chars() {
                if !c.is_ascii_alphanumeric() {
                    return Err(fmt::Error);
                }
                self.0.push(c);
            }
            Ok(())
        }
    }
    let mut name = Name(String::new());
    let _ = write!(name, "{message:?}");
    name.0
}

/// Requests that arrive with every keystroke or frame: they would push the
/// calls worth reading out of the ring.
pub fn is_noise(kind: &str) -> bool {
    matches!(
        kind,
        "Input" | "Resize" | "Sync" | "ForwardData" | "ForwardAck" | "EchoAck"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(n: u64) -> Call {
        Call {
            at_ms: n,
            who: "uid:1".into(),
            method: "List".into(),
            result: "ok",
            micros: 7,
        }
    }

    #[test]
    fn the_ring_forgets_the_oldest() {
        let mut log = CallLog::new(2);
        (1..=3).for_each(|n| log.push(call(n)));
        assert_eq!(log.render(), "2 uid:1 List ok 7us\n3 uid:1 List ok 7us\n");
    }

    #[test]
    fn a_zero_ring_keeps_nothing() {
        let mut log = CallLog::new(0);
        log.push(call(1));
        assert_eq!(log.render(), "");
    }

    #[test]
    fn the_kind_is_the_name_without_the_body() {
        #[derive(Debug)]
        enum M {
            Input { _bytes: Vec<u8> },
            Whoami { _req: u64 },
        }
        assert_eq!(
            kind_of(&M::Input {
                _bytes: b"secret".to_vec()
            }),
            "Input"
        );
        assert_eq!(kind_of(&M::Whoami { _req: 1 }), "Whoami");
        assert!(
            !kind_of(&M::Input {
                _bytes: b"secret".to_vec()
            })
            .contains("secret")
        );
    }
}
