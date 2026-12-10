//! `Opener` on the system browser. The URL is one argument to the platform
//! launcher, never interpolated into a shell string.

use std::process::Command;

use doc_view_app::{OpenError, Opener};
use url::Url;

pub struct SystemOpener;

#[cfg(target_os = "windows")]
fn launcher(url: &Url) -> Command {
    let mut c = Command::new("rundll32");
    c.arg("url.dll,FileProtocolHandler").arg(url.as_str());
    c
}

#[cfg(target_os = "macos")]
fn launcher(url: &Url) -> Command {
    let mut c = Command::new("open");
    c.arg(url.as_str());
    c
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn launcher(url: &Url) -> Command {
    let mut c = Command::new("xdg-open");
    c.arg(url.as_str());
    c
}

impl Opener for SystemOpener {
    fn open_external(&self, url: &Url) -> Result<(), OpenError> {
        launcher(url).spawn().map(|_| ()).map_err(|e| OpenError {
            url: url.to_string(),
            reason: e.to_string(),
        })
    }
}
