# Disposable Perforce lab

Use a fresh local P4 server to try Lintpile with synthetic files. You need a trusted development checkout, the [development tools](development.md), Python 3.11+ and an x86-64 Windows or Linux host. No Docker, system service, existing depot or administrator access is needed. The live example was tested on Windows; the Linux binary pins have not been exercised here.

## Set up once per checkout

From the repository root, review the [Perforce software terms](https://www.perforce.com/legal) and run:

```sh
mise run p4-setup
```

This is the only lab task that downloads Perforce software. It fetches the standalone `p4` and `p4d` binaries from Perforce over HTTPS, checks the SHA-256 pins in [perforce_lab.py](../experiments/perforce_lab.py) and places them in ignored `target/p4-lab/bin/`. It reuses matching files and refuses to overwrite mismatches. For offline setup, place both verified executables there yourself (include `.exe` on Windows, set executable permissions on Linux). The lab rechecks them before each launch.

The pins come from the 2026.2 [Windows](https://ftp.perforce.com/pub/perforce/r26.2/bin.ntx64/SHA256SUMS) and [Linux](https://ftp.perforce.com/pub/perforce/r26.2/bin.linux26x86_64/SHA256SUMS) distributions. Perforce can update builds at the same URL. If verification fails, check for local files from an older release or review the new publisher checksums and build before updating the pins. Don't disable verification. Cleaning `target/` removes these tools.

## Try a change

`mise run p4-lab` builds the debug CLI and opens `cmd.exe` on Windows or `/bin/sh` on Linux in a temporary client workspace. Run these commands **inside that shell only**:

```sh
python -c "from pathlib import Path; Path('demo.py').write_bytes(b'breakpoint()\n')"
p4 add demo.py
lintpile check --changelist default
```

Expect `smells/python-breakpoint` and exit 1. The lab sets `policy.fail_on_categories = []` so that the category filter does not suppress the failing exit status. Replace the local bytes, check again and submit to the disposable depot:

```sh
python -c "from pathlib import Path; Path('demo.py').write_bytes(b'pass\n')"
lintpile check --changelist default
p4 submit -d "Clean example"
lintpile check --since 0
exit
```

Both checks should exit 0. `exit` stops the server and **deletes the workspace, depot and tickets**. Start a new shell for a clean run. Don't use `p4 set`, modify machine settings, connect an existing workspace, or launch background clients from the shell.

## Run end-to-end tests

```sh
mise run p4-test
```

This builds Lintpile and runs [perforce_smoke.py](../experiments/perforce_smoke.py) in its own fresh lab. It compares diagnostic identities and exit statuses, exercises [pending and submitted range selection](vcs-inputs.md#perforce), and fails on unexpected results. No running shell is required. `mise run verify` runs offline lab unit tests, not the live server.

For another Python experiment under `experiments/`, reuse `with workspace() as (work, env, p4):` from `perforce_lab`. `work` is a `Path` with a minimal `lintpile.toml`; `p4("add", "demo.py")` runs in that client and raises on failure. Pass `cwd=work, env=env` and a timeout to any child CLI. Keep the temporary context open until all children exit.

## Isolation and recovery

The server listens on a temporary IPv4 loopback port. The harness assigns a random server ID with `p4d -xD` and checks tagged `ServerID` before setup. This works even when an unauthenticated `p4 info` omits the server root. A fresh password passes through standard input, not command arguments. Tickets, trust files and the server root live outside the client in the temporary directory. The parent shell's environment is unchanged.

Use trusted machines and synthetic data only. Loopback isn't isolation from other local users, and the shell has your normal filesystem permissions. If startup reports a port or identity conflict, retry with a fresh lab. On exceptions the harness stops its child. After a forced process or host shutdown, inspect the specific `p4d` command line and temporary `lintpile-p4-` directory before cleaning up. Never stop unrelated servers or delete temporary directories by wildcard.
