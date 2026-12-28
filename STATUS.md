# STATUS — SigmaOS-taskset

## Maturity

Beta — implemented, tested, oracle-verified.

## What works

- `sched_getaffinity`/`sched_setaffinity` over a 1024-bit `CpuSet`
  (kernel `cpu_set_t` layout).
- Mask spec: hex with commas stripped (`4,1`→`0x41`), optional `0x`.
- List spec: `a`, `a-b`, `a-b:s` stride; entries ≥1024 dropped.
- `-p` query (mask/list display), `-p` spec+pid set with
  current/new reporting (new value re-read post-set), `-a` per-thread
  iteration via `/proc/<pid>/task`.
- Exec mode: set self affinity then `execvp`; ENOENT→127, other→126.
- util-linux-faithful errors: `failed to parse CPU mask|list`,
  `invalid PID argument`, `failed to get|set pid N's affinity`,
  `failed to execute`, `bad usage`, and the `-p`-with-no-args quirk.

## Verification

- 9 lib + 12 CLI tests green; clippy `-D warnings` + fmt clean.
- Differential vs `/usr/bin/taskset` (util-linux 2.41.3): identical
  stdout/stderr/rc on 16 invocations including set/get round-trips on
  a live pid, mask/list display, EINVAL paths and usage errors.

## Known limits

- Mask display folds the set into u128 hex — systems with >128 possible
  CPUs would truncate the display (kernel still enforces correctly).
- `-V` prints SigmaOS branding appended to the util-linux version line.
