// SPDX-License-Identifier: GPL-3.0-or-later
//! taskset — show or change the CPU affinity of a process.
//!
//! Port of util-linux `taskset(1)`.

#![forbid(unsafe_code)]

use sigmaos_taskset::{
    display, errno_str, exec_command, get_affinity, parse_cpu_list, parse_mask, parse_pid,
    set_affinity, task_ids, CpuSet,
};
use std::process::ExitCode;

const USAGE: &str = "Usage: taskset [options] [mask | cpu-list] [pid|cmd [args...]]

Show or change the CPU affinity of a process.

Options:
 -a, --all-tasks         operate on all the tasks (threads) for a given pid
 -p, --pid               operate on existing given pid
 -c, --cpu-list          display and specify cpus in list format
 -h, --help              display this help
 -V, --version           display version

The default behavior is to run a new command:
    taskset 03 sshd -b 1024
You can retrieve the mask of an existing task:
    taskset -p 700
Or set it:
    taskset -p 03 700
List format uses a comma-separated list instead of a mask:
    taskset -pc 0,3,7-11 700
Ranges in list format can take a stride argument:
    e.g. 0-31:2 is equivalent to mask 0x55555555

For more details see taskset(1).
";

#[derive(Default)]
struct Cli {
    all_tasks: bool,
    pid_mode: bool,
    cpu_list: bool,
    /// Raw option token that enabled -p (for the quirky error msg).
    pid_flag: String,
    operands: Vec<String>,
    err: Option<String>,
    help: bool,
    version: bool,
}

fn bad_usage() -> ExitCode {
    eprintln!("taskset: bad usage");
    eprintln!("Try 'taskset --help' for more information.");
    ExitCode::from(1)
}

fn parse(argv: &[String]) -> Cli {
    let mut c = Cli::default();
    let mut i = 0;
    // util-linux stops option parsing at the first operand.
    while i < argv.len() {
        let a = &argv[i];
        if a == "--" {
            c.operands.extend(argv[i + 1..].iter().cloned());
            break;
        }
        if !a.starts_with('-') || a == "-" {
            c.operands.extend(argv[i..].iter().cloned());
            break;
        }
        if let Some(long) = a.strip_prefix("--") {
            match long {
                "all-tasks" => c.all_tasks = true,
                "pid" => {
                    c.pid_mode = true;
                    c.pid_flag = a.clone();
                }
                "cpu-list" => c.cpu_list = true,
                "help" => c.help = true,
                "version" => c.version = true,
                _ => {
                    c.err = Some(format!("unrecognized option '--{long}'"));
                    return c;
                }
            }
        } else {
            for ch in a[1..].chars() {
                match ch {
                    'a' => c.all_tasks = true,
                    'p' => {
                        c.pid_mode = true;
                        c.pid_flag = a.clone();
                    }
                    'c' => c.cpu_list = true,
                    'h' => c.help = true,
                    'V' => c.version = true,
                    _ => {
                        c.err = Some(format!("invalid option -- '{ch}'"));
                        return c;
                    }
                }
            }
        }
        i += 1;
    }
    c
}

fn parse_spec(spec: &str, cpu_list: bool) -> Result<CpuSet, String> {
    let kind = if cpu_list { "CPU list" } else { "CPU mask" };
    let r = if cpu_list {
        parse_cpu_list(spec)
    } else {
        parse_mask(spec)
    };
    r.ok_or_else(|| format!("failed to parse {kind}: {spec}"))
}

fn current_line(tid: libc::pid_t, set: &CpuSet, cpu_list: bool) {
    println!(
        "pid {tid}'s current affinity {}: {}",
        if cpu_list { "list" } else { "mask" },
        display(set, cpu_list)
    );
}

fn new_line(tid: libc::pid_t, set: &CpuSet, cpu_list: bool) {
    println!(
        "pid {tid}'s new affinity {}: {}",
        if cpu_list { "list" } else { "mask" },
        display(set, cpu_list)
    );
}

/// Set-mode for one tid: print current, set, print new (re-get).
/// Returns 0 on success, 1 on failure (error already printed).
fn set_one(tid: libc::pid_t, set: &CpuSet, cpu_list: bool) -> i32 {
    let cur = match get_affinity(tid) {
        Ok(s) => s,
        Err(e) => {
            eprintln!(
                "taskset: failed to get pid {tid}'s affinity: {}",
                errno_str(e)
            );
            return 1;
        }
    };
    current_line(tid, &cur, cpu_list);
    if let Err(e) = set_affinity(tid, set) {
        eprintln!(
            "taskset: failed to set pid {tid}'s affinity: {}",
            errno_str(e)
        );
        return 1;
    }
    // The kernel sanitises the mask — re-read for display.
    let new = get_affinity(tid).unwrap_or(*set);
    new_line(tid, &new, cpu_list);
    0
}

/// Query-mode for one tid: print current only.
fn query_one(tid: libc::pid_t, cpu_list: bool) -> i32 {
    match get_affinity(tid) {
        Ok(s) => {
            current_line(tid, &s, cpu_list);
            0
        }
        Err(e) => {
            eprintln!(
                "taskset: failed to get pid {tid}'s affinity: {}",
                errno_str(e)
            );
            1
        }
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let c = parse(&argv);

    if let Some(e) = &c.err {
        eprintln!("taskset: {e}");
        eprintln!("Try 'taskset --help' for more information.");
        return ExitCode::from(1);
    }
    if c.help {
        print!("{USAGE}");
        return ExitCode::from(0);
    }
    if c.version {
        println!("taskset from util-linux 2.41.3 (sigmaos-taskset 0.1.0)");
        return ExitCode::from(0);
    }

    if c.pid_mode {
        if c.operands.is_empty() {
            eprintln!("taskset: invalid PID argument: '{}'", c.pid_flag);
            return ExitCode::from(1);
        }
        if c.operands.len() > 2 {
            return bad_usage();
        }
        // One operand → pid (query). Two → spec + pid (set+report).
        let (spec, pid_s) = if c.operands.len() == 2 {
            (Some(c.operands[0].as_str()), c.operands[1].as_str())
        } else {
            (None, c.operands[0].as_str())
        };
        let set = match spec {
            Some(s) => match parse_spec(s, c.cpu_list) {
                Ok(set) => Some(set),
                Err(e) => {
                    eprintln!("taskset: {e}");
                    return ExitCode::from(1);
                }
            },
            None => None,
        };
        let pid = match parse_pid(pid_s) {
            Some(p) => p,
            None => {
                eprintln!("taskset: invalid PID argument: '{pid_s}'");
                return ExitCode::from(1);
            }
        };
        let tids = if c.all_tasks {
            task_ids(pid)
        } else {
            vec![pid]
        };
        let mut rc = 0;
        for tid in tids {
            let r = match &set {
                Some(s) => set_one(tid, s, c.cpu_list),
                None => query_one(tid, c.cpu_list),
            };
            if r != 0 {
                rc = r;
            }
        }
        return ExitCode::from(rc as u8);
    }

    // Exec mode: spec + command.
    if c.operands.len() < 2 {
        return bad_usage();
    }
    let spec = &c.operands[0];
    let set = match parse_spec(spec, c.cpu_list) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("taskset: {e}");
            return ExitCode::from(1);
        }
    };
    let code = exec_command(&set, c.all_tasks, &c.operands[1..]);
    ExitCode::from(code as u8)
}
