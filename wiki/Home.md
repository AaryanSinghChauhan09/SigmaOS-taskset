# SigmaOS-taskset

Show or change CPU affinity of a process: hex-mask and cpu-list specs, -p query/set reporting, -a all-threads, exec mode (util-linux taskset port)

**Status:** Beta · stability `beta` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `taskset`, `sigmaos-taskset`, `cpu-affinity`
- **Depends on:** none declared
- **Test evidence:** `21 tests green; differential vs util-linux 2.41.3 taskset byte-identical stdout/stderr/rc across 16 invocations`
- **Next milestone:** none — flag-complete port

## Overview

`taskset` shows or changes the CPU affinity of a process — a faithful
port of util-linux `taskset(1)` (2.41 semantics).

## Usage

```sh
sigmaos-taskset -p $$            # query current affinity mask
sigmaos-taskset -pc 0,2 $$       # query/set using cpu-list syntax
sigmaos-taskset ffff make -j8    # run a command restricted to CPUs 0-15
sigmaos-taskset -a -pc 0,1 1234  # apply to every thread of pid 1234
```

## Options

| Option | Meaning |
|---|---|
| `-a`, `--all-tasks` | operate on all threads of the pid (`/proc/<pid>/task`) |
| `-p`, `--pid` | operate on an existing pid instead of exec'ing |
| `-c`, `--cpu-list` | cpu-list syntax (`0-3:2`) instead of hex mask |
| `-h`, `--help` | usage |
| `-V`, `--version` | version |

## Behaviour notes

- Mask mode: hex digits with commas removed — `4,1` means `0x41`.
- List mode: `a`, `a-b`, `a-b:s` stride items joined by commas.
- `-p` with one operand queries; with two (spec + pid) it prints the
  current line, sets, then prints the new line **re-read from the
  kernel** (the kernel silently drops impossible CPUs).
- The kernel accepts a set iff it intersects the possible CPUs — an
  empty or fully out-of-range mask fails with `EINVAL`.
- Option parsing stops at the first operand (no getopt permutation).
- Quirks preserved: `taskset -p` with no operands reports
  `invalid PID argument: '-p'` (the option token itself).

## Development

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

Differential-tested against util-linux 2.41.3 `taskset`: stdout, stderr
and exit codes match across query/set mask+list modes, bad specs,
invalid pids, usage errors and exec paths.

## See Also

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-taskset)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
