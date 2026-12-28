// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI integration tests for sigmaos-taskset.

use std::process::Command;

fn taskset(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_sigmaos-taskset"))
        .args(args)
        .output()
        .unwrap()
}

fn self_pid() -> String {
    std::process::id().to_string()
}

#[test]
fn query_self_mask() {
    let pid = self_pid();
    let o = taskset(&["-p", &pid]);
    assert!(o.status.success());
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains(&format!("pid {pid}'s current affinity mask:")));
}

#[test]
fn query_self_list() {
    let pid = self_pid();
    let o = taskset(&["-pc", &pid]);
    assert!(o.status.success());
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("affinity list:"));
}

#[test]
fn set_and_report() {
    // Spawn a sleep, set affinity mask 1, expect current+new lines.
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = child.id().to_string();
    let o = taskset(&["-p", "1", &pid]);
    assert!(o.status.success());
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("current affinity mask:"));
    assert!(out.contains("new affinity mask: 1"));
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn bad_mask_fails() {
    let o = taskset(&["-p", "zz", &self_pid()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("failed to parse CPU mask: zz"));
}

#[test]
fn bad_list_fails() {
    let o = taskset(&["-pc", "zz", &self_pid()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("failed to parse CPU list: zz"));
}

#[test]
fn invalid_pid() {
    let o = taskset(&["-p", "1", "notapid"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("invalid PID argument: 'notapid'"));
}

#[test]
fn pid_flag_quirk() {
    // util-linux reports the option token itself when -p has no args.
    let o = taskset(&["-p"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("invalid PID argument: '-p'"));
    let o2 = taskset(&["-pc"]);
    assert!(String::from_utf8_lossy(&o2.stderr).contains("invalid PID argument: '-pc'"));
}

#[test]
fn bad_usage_cases() {
    for args in [&["-p", "1", "2", "3"][..], &["0x1"][..]] {
        let o = taskset(args);
        assert_eq!(o.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&o.stderr).contains("bad usage"));
    }
}

#[test]
fn exec_command_runs() {
    let o = taskset(&["ffff", "echo", "hello"]);
    assert!(o.status.success());
    assert_eq!(String::from_utf8_lossy(&o.stdout), "hello\n");
}

#[test]
fn exec_missing_127() {
    let o = taskset(&["ffff", "nosuchcmd-xyz"]);
    assert_eq!(o.status.code(), Some(127));
}

#[test]
fn exec_empty_mask_einval() {
    let o = taskset(&["0", "true"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("failed to set pid"));
}

#[test]
fn help_version() {
    let h = taskset(&["--help"]);
    assert!(h.status.success());
    assert!(String::from_utf8_lossy(&h.stdout).contains("Usage:"));
    let v = taskset(&["--version"]);
    assert!(v.status.success());
    assert!(String::from_utf8_lossy(&v.stdout).contains("taskset"));
}
