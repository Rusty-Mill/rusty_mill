//! DLL naming and the licence notice WinFsp's FLOSS exception requires.

/// Where users get WinFsp (the project's repository, as the exception requires).
pub const WINFSP_URL: &str = "https://github.com/winfsp/winfsp";

/// The notice ADR-0014 requires in UI and user-facing docs (FLOSS exception, condition 2).
pub const ATTRIBUTION: &str =
    "WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos - https://github.com/winfsp/winfsp";

/// The WinFsp DLL for this build's CPU: one of the three the FLOSS exception names
/// that we support (`winfsp-msil.dll` is for .NET and not used).
#[must_use]
pub const fn dll_name() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "winfsp-a64.dll"
    } else if cfg!(target_arch = "x86") {
        "winfsp-x86.dll"
    } else {
        "winfsp-x64.dll"
    }
}

/// The absolute DLL path under WinFsp's install directory, or `None` when
/// `install_dir` is not an absolute path (a relative one could be planted).
#[must_use]
pub fn dll_path(install_dir: &str) -> Option<String> {
    let b = install_dir.as_bytes();
    let drive = b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/');
    let unc = install_dir.starts_with("\\\\");
    if !(drive || unc) {
        return None;
    }
    let sep = if install_dir.ends_with(['\\', '/']) {
        ""
    } else {
        "\\"
    };
    Some(format!("{install_dir}{sep}bin\\{}", dll_name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dll_path_joins_bin_and_requires_an_absolute_dir() {
        let n = dll_name();
        assert_eq!(
            dll_path("C:\\Program Files (x86)\\WinFsp\\"),
            Some(format!("C:\\Program Files (x86)\\WinFsp\\bin\\{n}"))
        );
        assert_eq!(
            dll_path("C:\\WinFsp"),
            Some(format!("C:\\WinFsp\\bin\\{n}"))
        );
        assert_eq!(
            dll_path("\\\\srv\\share\\WinFsp"),
            Some(format!("\\\\srv\\share\\WinFsp\\bin\\{n}"))
        );
        assert_eq!(dll_path("WinFsp"), None);
        assert_eq!(dll_path(".\\WinFsp"), None);
        assert_eq!(dll_path(""), None);
    }

    #[test]
    fn dll_is_a_winfsp_native_dll() {
        let n = dll_name();
        assert!(n.starts_with("winfsp-") && n.ends_with(".dll") && !n.contains("msil"));
    }

    #[test]
    fn attribution_carries_the_required_notice_and_link() {
        assert!(ATTRIBUTION
            .contains("WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos"));
        assert!(ATTRIBUTION.contains(WINFSP_URL));
    }
}
