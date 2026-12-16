# boatr

An independent Rust CLI for Boat sandboxes, built on boat-sdk-rs.

## Installation

After the first release syncs to [the Homebrew tap](https://github.com/ch55secake/homebrew-tap), run:

```sh
brew install ch55secake/tap/boatr
```

Or build from source with Rust 1.95 or newer: `cargo install --locked --path .`.

## Getting started

Set `BOAT_API_KEY` to a [Boat API key](https://docs.boat.dev/api-keys).
Use `--org NAME` or `BOAT_ORG` to select an organization.

```sh
boatr list
boatr info ID --json
boatr ssh ID
boatr exec ID 'pwd && ls'
boatr scp ./file ID:/tmp/file
boatr forward ID --remote 3000
```

`exec` returns the remote exit code. Pass a single string for shell syntax
or separate arguments to preserve spaces and special characters.

## SSH

`ssh`, `scp` and `forward` use OpenSSH on macOS and Linux. On first use,
boatr generates `~/.ssh/boatr` with `ssh-keygen`. To use an existing key
and its `.pub` file, specify `-i PATH` or `BOATR_IDENTITY`. The CLI registers
the public key with Boat and verifies the server against Boat's host key.

OpenSSH takes over the terminal directly. It probes a silent server every
five seconds and disconnects after three unanswered probes. Adjust these with
`--alive-interval` and `--alive-count` or `BOATR_ALIVE_INTERVAL` and
`BOATR_ALIVE_COUNT`. To disconnect immediately in an interactive session,
press Enter, then type `~.`.

## Push a directory

```sh
boatr push ID .
boatr push ID ./src --to /home/user/project/src
```

`push` copies the directory contents to `/home/user/<directory name>` by
default. Inside a Git worktree it copies tracked files with local changes
and non-ignored untracked files. Outside Git it includes hidden files and
empty directories. Symlinks are copied as links. The transfer streams over
SSH and needs `tar` on the sandbox. Matching files are replaced; unrelated
remote files are left in place.

## Files

Use `boatr files` to work with sandbox files without an SSH session.
Relative sandbox paths start at `/home/user`.

```sh
boatr files ls ID --json
boatr files mkdir ID build
boatr files put ID ./archive.tar build/archive.tar
boatr files mv ID build/archive.tar build/result.tar
boatr files get ID build/result.tar ./result.tar
boatr files get ID notes.txt - | head
boatr files rm ID build/result.tar
```

Uploads replace the remote file. Downloads default to the remote filename
in the current directory and replace it only after the transfer completes.
Use `-` for raw stdout instead of a local path. `mv` requires `--overwrite`
to replace an existing destination. `rm -r` removes a directory and its contents.

## Snapshots

Save a reusable snapshot under a name, check its status, then create a
sandbox from it once ready. Reusing a name replaces the previous save.

```sh
boatr snapshot ID dev-base
boatr snapshot saved dev-base
boatr new --from dev-base
boatr snapshot rm dev-base --yes
```

Use `boatr snapshot saved` to list saved names. Ordinary filesystem snapshots
have their own IDs and can be inspected without starting the sandbox:

```sh
boatr snapshots --all
boatr snapshots ID --limit 10
boatr snapshot latest ID
boatr snapshot tree SNAPSHOT_ID
boatr snapshot pull SNAPSHOT_ID -o ./restore
boatr snapshot pull SNAPSHOT_ID --path /home/user/project/report.txt
boatr snapshot delete SNAPSHOT_ID --yes
```

`tree` and `pull` also accept a `bx_` sandbox ID for its latest snapshot.
`pull` writes to a new directory named after the snapshot unless `--out` is
given. Repeat `--path` to select multiple files or folders. Restores reject
absolute archive entries, parent traversal, and links with absolute or parent
targets. `snapshot delete --all ID --yes` permanently deletes all ordinary
snapshots of one sandbox.

## Sandbox lifecycle

```sh
boatr new --name dev --ttl 3600
boatr stop ID
boatr resume ID
boatr fork ID
boatr delete ID --yes
```

These commands report the requested operation without waiting for it to finish.
Use `boatr info ID` to check state. Deletion permanently removes the sandbox and snapshots.

Generate shell completions with `boatr completions zsh` (also bash, fish,
PowerShell and Elvish).
