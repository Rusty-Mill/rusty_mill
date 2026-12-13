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

/// `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`.
pub const SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
/// `LOAD_LIBRARY_SEARCH_SYSTEM32`.
pub const SEARCH_SYSTEM32: u32 = 0x0000_0800;
/// How WinFsp's DLL and its dependencies are looked up: only the DLL's own install directory,
/// then System32. Never the current directory, `PATH`, the application directory or user dirs.
pub const LOAD_FLAGS: u32 = SEARCH_DLL_LOAD_DIR | SEARCH_SYSTEM32;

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

    /// `LOAD_LIBRARY_SEARCH_APPLICATION_DIR`, `_USER_DIRS` and `_DEFAULT_DIRS`: each can reach a
    /// directory an attacker controls, so none may be used to load WinFsp.
    const SEARCH_BROAD: u32 = 0x0000_0200 | 0x0000_0400 | 0x0000_1000;

    #[test]
    fn load_policy_is_install_dir_plus_system32_only() {
        assert_eq!(LOAD_FLAGS & SEARCH_DLL_LOAD_DIR, SEARCH_DLL_LOAD_DIR);
        assert_eq!(LOAD_FLAGS & SEARCH_SYSTEM32, SEARCH_SYSTEM32);
        assert_eq!(
            LOAD_FLAGS & SEARCH_BROAD,
            0,
            "no application, user or default dirs"
        );
        assert_eq!(
            LOAD_FLAGS,
            SEARCH_DLL_LOAD_DIR | SEARCH_SYSTEM32,
            "no other bits"
        );
    }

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

    #[test]
    fn readme_carries_the_required_notice() {
        let readme = include_str!("../README.md");
        assert!(
            readme.contains("WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos")
        );
        assert!(readme.contains(WINFSP_URL));
    }
}
