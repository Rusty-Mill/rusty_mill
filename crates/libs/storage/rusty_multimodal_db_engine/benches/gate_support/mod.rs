//! Shared by the paged-storage gate benches (`vs_sqlite`, `paged_gates`):
//! knobs read from the environment, medians, page-cache eviction, resident
//! memory, and the machine line every baseline records
//! (`crates/apps/rusty_multimodal_db/docs/design/paged-records/gates.md`).
//!
//! Page-cache eviction and RSS call the platform's C library or kernel32
//! directly, which the binary links already, so the benches need no new
//! dependency. Each call says where it is unsupported instead of guessing.

// Each bench uses a subset of these helpers.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::str::FromStr;

/// A comma-separated list from `name`, or `default` when unset or empty.
///
/// # Panics
///
/// When an entry does not parse: a bench run with a typo should stop, not
/// silently measure something else.
pub fn env_list<T: FromStr + Clone>(name: &str, default: &[T]) -> Vec<T> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value
            .split(',')
            .map(|item| {
                item.trim()
                    .replace('_', "")
                    .parse()
                    .unwrap_or_else(|_| panic!("{name}: cannot parse {item:?}"))
            })
            .collect(),
        _ => default.to_vec(),
    }
}

/// A count from `name`, or `default`.
pub fn env_count(name: &str, default: usize) -> usize {
    env_list(name, &[default])
        .first()
        .copied()
        .unwrap_or(default)
}

/// Words from `name` (lowercased), or `default`.
pub fn env_words(name: &str, default: &[&str]) -> Vec<String> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => value
            .split(',')
            .map(|word| word.trim().to_lowercase())
            .collect(),
        _ => default.iter().map(|word| (*word).to_owned()).collect(),
    }
}

/// The median of `values` (the mean of the middle two for an even count).
/// The gates compare medians of 5 runs (design §12).
pub fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    match sorted.len() {
        0 => f64::NAN,
        n if n % 2 == 1 => sorted[mid],
        _ => (sorted[mid - 1] + sorted[mid]) / 2.0,
    }
}

/// A fresh, empty scratch directory for one run. `PAGED_BENCH_DIR` puts
/// it on a chosen filesystem (the gate runs need a real disk, not tmpfs).
pub fn scratch(bench: &str, name: &str) -> PathBuf {
    let root = std::env::var_os("PAGED_BENCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = root.join(format!("{bench}_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Bytes of every file directly in `dir`.
pub fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| entry.metadata().ok())
                .filter(std::fs::Metadata::is_file)
                .map(|metadata| metadata.len())
                .sum()
        })
        .unwrap_or(0)
}

/// OS, architecture and logical CPUs, for the baseline record.
pub fn machine_line() -> String {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    format!(
        "{} {}, {cpus} logical CPUs",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// Drop every file in `dir` from the OS page cache, so the next read comes
/// from disk (PAGED-G2). Each file is synced first: `POSIX_FADV_DONTNEED`
/// drops only clean pages. Returns `false` where this is unsupported, and
/// the bench reports the round as warm.
pub fn drop_page_cache(dir: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        let mut all = true;
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_file() {
                all &= linux::drop_file(&path);
            }
        }
        all
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        false
    }
}

/// This process's resident set size in bytes (PAGED-G4): `VmRSS` on Linux,
/// the working set on Windows, `None` elsewhere.
pub fn rss_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kib * 1024)
    }
    #[cfg(windows)]
    {
        windows::working_set()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::os::fd::AsRawFd;
    use std::path::Path;

    /// `POSIX_FADV_DONTNEED` on Linux.
    const POSIX_FADV_DONTNEED: i32 = 4;

    extern "C" {
        // glibc and musl: `int posix_fadvise(int, off_t, off_t, int)`, with
        // a 64-bit `off_t` on every 64-bit Linux target.
        fn posix_fadvise(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
    }

    pub(super) fn drop_file(path: &Path) -> bool {
        let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
        else {
            return false;
        };
        if file.sync_all().is_err() {
            return false;
        }
        // SAFETY: `file` stays open for the call, so the descriptor is
        // valid; offset 0 with length 0 means the whole file; the call
        // only advises the kernel and touches no memory of ours.
        let rc = unsafe { posix_fadvise(file.as_raw_fd(), 0, 0, POSIX_FADV_DONTNEED) };
        rc == 0
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    /// `PROCESS_MEMORY_COUNTERS` from psapi.h.
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    pub(super) fn working_set() -> Option<u64> {
        let mut counters = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            ..Default::default()
        };
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle that needs no
        // closing; `counters` is a live, correctly sized
        // `PROCESS_MEMORY_COUNTERS` whose `cb` says so, and the call writes
        // only within it.
        let ok =
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        (ok != 0).then_some(counters.working_set_size as u64)
    }
}
