// SPDX-License-Identifier: GPL-3.0-or-later
//! taskset — show or change CPU affinity of a process.
//!
//! Faithful port of util-linux `taskset(1)` semantics:
//!
//! - mask mode (default): the CPU spec is hex digits with commas
//!   simply removed — `4,1` means `0x41`
//! - `-c`/`--cpu-list`: comma-separated cpu indices with `a-b` ranges
//!   and `a-b:s` stride syntax
//! - `-p`/`--pid`: operate on an existing pid; one operand queries,
//!   two (spec + pid) sets and reports old/new affinity
//! - `-a`/`--all-tasks`: apply to every thread of the pid
//! - without `-p`: set affinity on self then `execvp` the command
//! - the kernel accepts a set iff it intersects the possible CPUs;
//!   out-of-range list entries are truncated to the 1024-bit mask

#![warn(missing_docs)]

use std::ffi::CString;
use std::io;

/// Mask width in bits (kernel `cpu_set_t` is 1024 bits).
pub const MASK_BITS: usize = 1024;
const WORDS: usize = MASK_BITS / 64;

/// A 1024-bit CPU set, little-endian u64 words like `cpu_set_t`.
#[derive(Clone, Copy)]
pub struct CpuSet {
    words: [u64; WORDS],
}

impl CpuSet {
    /// Empty set.
    pub fn empty() -> Self {
        Self { words: [0; WORDS] }
    }

    /// Set bit `cpu` (indices >= MASK_BITS are dropped).
    pub fn set(&mut self, cpu: usize) {
        if cpu < MASK_BITS {
            self.words[cpu / 64] |= 1u64 << (cpu % 64);
        }
    }

    /// Test bit `cpu`.
    pub fn get(&self, cpu: usize) -> bool {
        cpu < MASK_BITS && (self.words[cpu / 64] >> (cpu % 64)) & 1 == 1
    }

    /// Iterate set cpu indices in ascending order.
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        (0..MASK_BITS).filter(move |&c| self.get(c))
    }

    /// `true` when no bits are set.
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    /// Raw pointer for `sched_*affinity` calls.
    pub fn as_ptr(&self) -> *const u64 {
        self.words.as_ptr()
    }
    /// Mutable raw pointer.
    pub fn as_mut_ptr(&mut self) -> *mut u64 {
        self.words.as_mut_ptr()
    }
}

/// Parse a mask-mode spec: hex digits, commas removed, optional
/// `0x` prefix. Returns None on invalid characters.
/// An empty result parses as 0 (the kernel then rejects it).
pub fn parse_mask(spec: &str) -> Option<CpuSet> {
    let cleaned: String = spec.chars().filter(|&c| c != ',').collect();
    let hex = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
        .unwrap_or(&cleaned);
    if hex.is_empty() {
        return Some(CpuSet::empty());
    }
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    // Parse from the right so arbitrarily long masks keep their low
    // MASK_BITS bits (higher bits are simply dropped).
    let mut set = CpuSet::empty();
    let digits: Vec<u8> = hex.bytes().collect();
    for (i, &d) in digits.iter().rev().enumerate() {
        let bitpos = i * 4;
        if bitpos >= MASK_BITS {
            break;
        }
        let v = (d as char).to_digit(16).unwrap() as u64;
        for b in 0..4 {
            if bitpos + b < MASK_BITS && (v >> b) & 1 == 1 {
                set.set(bitpos + b);
            }
        }
    }
    Some(set)
}

/// Parse a `-c` cpu-list spec: `a`, `a-b`, `a-b:s` joined by commas.
/// Entries >= MASK_BITS are silently dropped.
pub fn parse_cpu_list(spec: &str) -> Option<CpuSet> {
    let mut set = CpuSet::empty();
    if spec.is_empty() {
        return None;
    }
    for part in spec.split(',') {
        if part.is_empty() {
            return None;
        }
        let (range, stride) = match part.split_once(':') {
            Some((r, s)) => (r, s.parse::<usize>().ok()?),
            None => (part, 1),
        };
        if stride == 0 {
            return None;
        }
        let (lo, hi) = match range.split_once('-') {
            Some((a, b)) => (a.parse::<usize>().ok()?, b.parse::<usize>().ok()?),
            None => {
                let v = range.parse::<usize>().ok()?;
                (v, v)
            }
        };
        if lo > hi {
            return None;
        }
        let mut cpu = lo;
        while cpu <= hi {
            set.set(cpu);
            cpu = cpu.saturating_add(stride);
        }
    }
    Some(set)
}

/// Format a set as a hex mask (lowercase, no leading zeros).
pub fn format_mask(set: &CpuSet) -> String {
    // Fold the 1024-bit set into u128 for display; bits above 128
    // cannot be represented — they are OR-ed modulo (documented).
    let mut v: u128 = 0;
    for c in set.iter() {
        if c < 128 {
            v |= 1u128 << c;
        }
    }
    if v == 0 {
        "0".to_string()
    } else {
        format!("{v:x}")
    }
}

/// Format a set as a cpu list: `0-3,5,8-9`.
pub fn format_list(set: &CpuSet) -> String {
    let cpus: Vec<usize> = set.iter().collect();
    if cpus.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut i = 0;
    while i < cpus.len() {
        let start = cpus[i];
        let mut end = start;
        while i + 1 < cpus.len() && cpus[i + 1] == end + 1 {
            i += 1;
            end = cpus[i];
        }
        if !out.is_empty() {
            out.push(',');
        }
        if start == end {
            out.push_str(&start.to_string());
        } else {
            out.push_str(&format!("{start}-{end}"));
        }
        i += 1;
    }
    out
}

/// `sched_getaffinity` for `pid` (0 = self). Err is errno.
pub fn get_affinity(pid: libc::pid_t) -> Result<CpuSet, i32> {
    let mut set = CpuSet::empty();
    let rc = unsafe {
        libc::sched_getaffinity(
            pid,
            (WORDS * 8) as libc::size_t,
            set.as_mut_ptr() as *mut libc::cpu_set_t,
        )
    };
    if rc == 0 {
        Ok(set)
    } else {
        Err(io::Error::last_os_error().raw_os_error().unwrap_or(-1))
    }
}

/// `sched_setaffinity` for `pid`. Err is errno.
pub fn set_affinity(pid: libc::pid_t, set: &CpuSet) -> Result<(), i32> {
    let rc = unsafe {
        libc::sched_setaffinity(
            pid,
            (WORDS * 8) as libc::size_t,
            set.as_ptr() as *const libc::cpu_set_t,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error().raw_os_error().unwrap_or(-1))
    }
}

/// All thread ids under `/proc/<pid>/task` (falls back to `[pid]`).
pub fn task_ids(pid: libc::pid_t) -> Vec<libc::pid_t> {
    let mut ids = vec![pid];
    let dir = format!("/proc/{pid}/task");
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut tids: Vec<libc::pid_t> = rd
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().to_str().and_then(|s| s.parse().ok()))
            .collect();
        if !tids.is_empty() {
            tids.sort_unstable();
            ids = tids;
        }
    }
    ids
}

/// Bare strerror without Rust's "(os error N)" suffix.
pub fn errno_str(e: i32) -> String {
    let s = io::Error::from_raw_os_error(e).to_string();
    s.find(" (os error ")
        .map(|p| s[..p].to_string())
        .unwrap_or(s)
}

/// Display form of a set in the requested mode.
pub fn display(set: &CpuSet, cpu_list: bool) -> String {
    if cpu_list {
        format_list(set)
    } else {
        format_mask(set)
    }
}

/// Parse a pid argument: all digits → value. None otherwise.
pub fn parse_pid(s: &str) -> Option<libc::pid_t> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<libc::pid_t>().ok()
}

/// Build execvp argv for prog+args (shared helper for the CLI).
pub fn make_c_strings(prog: &str, args: &[String]) -> Option<(CString, Vec<CString>)> {
    let p = CString::new(prog).ok()?;
    let a: Vec<CString> = args
        .iter()
        .map(|s| CString::new(s.as_bytes()).unwrap_or_default())
        .collect();
    Some((p, a))
}

/// Set affinity on self (all threads when `all_tasks`) then exec the
/// command. Returns the exit code when exec fails; never returns on
/// success.
pub fn exec_command(set: &CpuSet, all_tasks: bool, cmd: &[String]) -> i32 {
    let self_pid = unsafe { libc::getpid() };
    let tids = if all_tasks {
        task_ids(self_pid)
    } else {
        vec![self_pid]
    };
    for tid in tids {
        if let Err(e) = set_affinity(tid, set) {
            eprintln!(
                "taskset: failed to set pid {self_pid}'s affinity: {}",
                errno_str(e)
            );
            return 1;
        }
    }
    let prog = &cmd[0];
    let c_prog = match CString::new(prog.as_str()) {
        Ok(c) => c,
        Err(_) => {
            eprintln!("taskset: failed to execute {prog}: Invalid argument");
            return 126;
        }
    };
    let c_args: Vec<CString> = cmd[1..]
        .iter()
        .map(|a| CString::new(a.as_bytes()).unwrap_or_default())
        .collect();
    let mut argv: Vec<*const libc::c_char> = Vec::with_capacity(c_args.len() + 2);
    argv.push(c_prog.as_ptr());
    for a in &c_args {
        argv.push(a.as_ptr());
    }
    argv.push(std::ptr::null());
    unsafe {
        libc::execvp(c_prog.as_ptr(), argv.as_ptr());
    }
    let e = io::Error::last_os_error().raw_os_error().unwrap_or(-1);
    eprintln!("taskset: failed to execute {prog}: {}", errno_str(e));
    if e == libc::ENOENT {
        127
    } else {
        126
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_parse_hex() {
        let s = parse_mask("ffff").unwrap();
        assert!(s.get(0) && s.get(15) && !s.get(16));
        assert_eq!(format_mask(&s), "ffff");
    }

    #[test]
    fn mask_parse_commas_concat() {
        // "4,1" → hex digits "41" → 0x41
        let s = parse_mask("4,1").unwrap();
        assert_eq!(format_mask(&s), "41");
        let s2 = parse_mask("0,2").unwrap();
        assert_eq!(format_mask(&s2), "2");
    }

    #[test]
    fn mask_parse_0x_and_bad() {
        assert_eq!(format_mask(&parse_mask("0x10").unwrap()), "10");
        assert!(parse_mask("zz").is_none());
        assert!(parse_mask("notapid").is_none());
        assert!(parse_mask("0x").unwrap().is_empty());
    }

    #[test]
    fn list_parse_ranges_stride() {
        let s = parse_cpu_list("0-3:2").unwrap();
        let v: Vec<usize> = s.iter().collect();
        assert_eq!(v, vec![0, 2]);
        let s2 = parse_cpu_list("1,3-4").unwrap();
        assert_eq!(format_list(&s2), "1,3-4");
        assert!(parse_cpu_list("zz").is_none());
        assert!(parse_cpu_list("5-2").is_none());
        assert!(parse_cpu_list("").is_none());
    }

    #[test]
    fn list_drops_high_bits() {
        let s = parse_cpu_list("0,2000").unwrap();
        assert!(s.get(0));
        assert!(!s.get(2000)); // >= MASK_BITS dropped
        assert_eq!(format_list(&s), "0");
    }

    #[test]
    fn format_list_ranges() {
        let mut s = CpuSet::empty();
        for c in [0, 1, 2, 5, 8, 9] {
            s.set(c);
        }
        assert_eq!(format_list(&s), "0-2,5,8-9");
        assert_eq!(format_mask(&s), "327");
    }

    #[test]
    fn parse_pid_rules() {
        assert_eq!(parse_pid("123").unwrap(), 123);
        assert!(parse_pid("").is_none());
        assert!(parse_pid("0x1").is_none());
        assert!(parse_pid("-1").is_none());
        assert!(parse_pid("12a").is_none());
    }

    #[test]
    fn affinity_roundtrip_self() {
        let cur = get_affinity(0).unwrap();
        assert!(!cur.is_empty());
        // Setting the same mask back must succeed.
        assert!(set_affinity(0, &cur).is_ok());
    }

    #[test]
    fn errno_str_clean() {
        assert_eq!(errno_str(libc::ESRCH), "No such process");
        assert!(!errno_str(libc::EINVAL).contains("os error"));
    }
}
