# boatr

An independent Rust CLI for Boat sandboxes, built on boat-sdk-rs.

## Installation

After the first release syncs to [the Homebrew tap](https://github.com/ch55secake/homebrew-tap), run:

```sh
brew install ch55secake/tap/boatr
```

Or build from source with Rust 1.95 or newer: `cargo install --locked --path .`.

## Getting started

Run `boatr login` and approve access in your browser. Select only the
permissions and sandboxes you want to use. Run `boatr status` to see your
authentication method and granted scopes. Use `--org NAME` or `BOAT_ORG`
to select an organization.

```sh
boatr login
boatr list
boatr info ID --json
boatr ssh ID
boatr exec ID 'pwd && ls'
boatr scp ./file ID:/tmp/file
boatr forward ID --remote 3000
```

`exec` returns the remote exit code. Pass a single string for shell syntax
or separate arguments to preserve spaces and special characters.

## Coding agents

```sh
boatr prompt ID --new --provider codex 'Explain the failing tests'
boatr prompt ID --attach report.pdf --image screenshot.png 'Compare the results'
boatr conversations ID
boatr prompt ID --resume CONVERSATION_ID 'Fix the first failure'
boatr events ID --convo CONVERSATION_ID --follow
boatr steer ID --convo CONVERSATION_ID 'Also check the integration tests'
boatr interrupt ID --convo CONVERSATION_ID
```

`prompt` uses your Agents dashboard defaults unless you specify `--provider`
or `--model`. Without `--new` or `--resume`, Boat continues the most recently
active conversation. Use `-` as the message to read from stdin.
Repeat `--attach` (alias `--image`) for local files up to 20 MiB combined.
Use `--fast` or `--ultrafast` on supported models; higher rates may apply.

By default, `prompt` polls for reply updates once a second, prints the
reply to stdout and IDs to stderr, and exits nonzero if the turn fails or
is interrupted. Ctrl-C stops watching. **`interrupt ID` without `--convo`
stops all running conversations on that sandbox.**

```sh
turn=$(boatr prompt ID --detach - < task.txt)
boatr prompt-status ID "$turn"
boatr events ID --type prompt,response --json
```

`events` prints the history before following new events with `-f`.
With `--json`, events and foreground prompts emit JSON Lines. An updated
event replaces the previous record with the same event ID.

Existing OAuth users can run `boatr login` again to grant `agent.prompt`
for prompting, steering and interrupting. Grant `sandbox.read` to follow
replies and inspect history.

## Sandbox context

`boatr use ID` saves a default sandbox across shells. `boatr current` shows
the effective ID and `boatr use --clear` removes the saved choice. Set
`BOATR_CURRENT` for a shell-only override. Inside a sandbox, `self` uses
`BOAT_SANDBOX_ID`, also the fallback when no selection exists.

Use `boatr ssh`, `boatr info` or `boatr ps` without an ID, or pass `current`
explicitly, e.g. `boatr exec current pwd`. Deletion requires an explicit target.

## Commands and processes

```sh
boatr run --push . -- cargo test
boatr run --from dev --timeout 120 --keep -- 'pwd && ls'
```

`run` creates a sandbox, waits for readiness, optionally uploads a directory
and streams one command. It requests deletion even on failure or Ctrl-C
during execution unless you pass `--keep`. It returns the remote exit code
and reports list-price usage when available. The command timeout defaults
to unlimited; `--ttl` sets the sandbox lifetime separately.

```sh
boatr exec ID --stream 'cargo test'
job=$(boatr exec ID --detach 'npm run dev')
boatr exec ID --status "$job"
boatr exec ID --attach "$job"
boatr exec ID --kill "$job"
```

`--attach` starts at the beginning of the logs and returns the command's
exit code. It resumes both channels when Boat requests a reconnect.
Interrupting the attachment leaves the detached job running. With `--json`,
`--stream` and `--attach` emit one JSON object per line.

Use `--timeout 0` for an unlimited run. Timeouts above 600 seconds also
start a detached job and follow its output. The CLI enforces those longer
deadlines while connected, so keep it running for the timeout to apply.
Timed-out commands return exit code 124.

```sh
boatr ps ID
boatr history ID --mode commands --limit 20
boatr history ID cmd_example --follow
boatr history ID cmd_example --stderr
```

`ps` shows OS process IDs and labels stored samples from stopped sandboxes.
Use the Boat process ID from `--detach` for process controls and the
`cmd_…` history ID for stored logs. History reads stdout by default;
`--stderr` selects the other channel.

## Authentication

`boatr login` uses Boat OAuth with PKCE. Use `boatr login --no-browser`
to open the printed link yourself. The browser must be able to reach the
CLI at `http://localhost:47863/callback`. For a remote shell, forward
port 47863 to that machine.

The CLI stores the token pair in a private file at
`~/.config/boatr/session.json` (or `$XDG_CONFIG_HOME/boatr/session.json`)
and refreshes it automatically. `boatr logout` revokes the grant and
removes the file. Run `boatr login` again to change permissions.

For scripts and CI, set `BOAT_API_KEY` to a [Boat API key](https://docs.boat.dev/api-keys).
It takes precedence over a saved login. Custom API URLs require an API key;
saved OAuth credentials are used only with Boat's hosted API.

## Hosted ports and interactive sessions

```sh
boatr host ID 3000 --localhost --title "Dev server"
boatr host ID 8080 --public
boatr desktop ID --theme dark
boatr desktop ID --vnc --no-browser
boatr browser ID --profile /data/chrome --open
```

`host` prints a private HTTPS URL by default. Use `--localhost` for a
service bound to loopback, or `--public` to allow access without a token.
`browser` prints a Chrome-only session URL. Both accept `--open`.

`desktop` opens the URL automatically in an interactive terminal. Use
`--no-browser`, redirect stdout, or pass `--json` to just get the URL.
`--vnc` waits up to 90 seconds for a private noVNC session.

Private links contain access tokens. Keep them out of shared logs.
For existing OAuth sessions, run `boatr login` again to grant `host`
for ports and `desktop` for desktop and browser sessions.

## Data processing and retention

```sh
boatr dpa text
boatr dpa download -o agreement.pdf
boatr subprocessors download -o providers.pdf
boatr data-retention status
boatr deletion status OPERATION_ID
```

`dpa download` saves the standard agreement. `dpa send` previews the
agreement; add `--yes` to email the signer. Use `subprocessors notify add
EMAIL` to subscribe to changes. `data-retention enable --yes` permanently
deletes archived data and enables deletion on stop. Boat requires a
first-party browser session (`BOAT_SESSION_TOKEN`) for this change.

## Customer-held keys

`boatr` uses the Rust SDK directly. No helper or separate CLI login is
needed. Check `boatr key status` first. If you already use a customer key,
verify your existing age identity against Boat and pin it on this machine:

```sh
boatr key pin --key-file ./customer-key.txt
boatr key public
boatr key send ID
boatr ai push ID
boatr env push work ID
```

To enable encryption for the first time, use `boatr key create` or
`boatr key use PATH`. Registration requires sufficient account privileges.
Creation saves a private file before contacting the registration endpoint
and never overwrites it. Back it up. If activation is interrupted, retry
`key use` with the same file. Returned setup scripts are saved privately
for manual use, never executed automatically.

Pins and rotation records live under `$XDG_CONFIG_HOME/boatr/keys`
(default `~/.config/boatr/keys`), scoped to the API, account and explicit
`--org`. The selected key file is remembered. `--key-file` or `BOAT_KEY_FILE`
overrides it; `BOAT_PRIVATE_KEY` supplies an in-memory identity when no
file override is set. Use mode `0600` for identity files.

`new`, `resume` and `fork` deliver restore keys automatically. If delivery
is pending, retry `key send ID` for each reported sandbox instead of
repeating provisioning. `ai push` sends supported provider variables and
optional `--codex-auth FILE`; `env push NAME` targets running sandboxes of
that environment unless you supply IDs. Sealed prompts support `--detach`;
attachments and speed overrides are unavailable. The SDK rejects unsupported
protected operations, including command streaming. Sealed provisioning
doesn't support network overrides, `--keep-files`, fork `--no-snapshots`
or `--beta-resume-memory-snapshot`.

`key rotate` keeps both files; rerun it to resume an interrupted rotation.
Update any file override after rotation. `key recover --old-key-file PATH`
rewraps data to the current key. With encryption off, add `--boat-managed`
to release it to Boat. `key off --yes` returns encryption to Boat.
`key forget --yes --confirm NAME` permanently deletes locked data and
requires a first-party `BOAT_SESSION_TOKEN` on the hosted API.

## GitHub Actions

```sh
boatr ci connect --account my-org
boatr ci repos
boatr ci --repo my-org/project --state failed
boatr ci logs JOB_ID -f
boatr ci public my-org
```

`ci connect` returns the GitHub installation link. `ci public ACCOUNT`
reads the current setting. Add `on --users alice,bob` to restrict public
jobs to those users or `off` to disable them. Changes require an admin key.

## OAuth applications

```sh
boatr app list
boatr app create demo --no-secret --redirect-uri http://localhost:4321/callback
boatr app update CLIENT_ID --website https://example.org
```

Use an administrator API key. `app disconnect` removes a connected
product's access. `app secret` rotates a confidential app's secret; save
the returned value immediately. `app delete CLIENT_ID --yes` removes an
owned application for all users.

## Webhooks and telemetry

```sh
boatr webhook create https://example.org/hook -e ready,error
boatr webhook list
boatr telemetry set https://otlp.example.org:4318
boatr telemetry
```

Webhook creation and rotation print a one-time signing secret. `telemetry set`
replaces the export configuration, including headers (`-H KEY=VALUE`), and
reports whether the test export succeeded. Use `telemetry unset` to disable
it. These commands require an administrator API key.

## Billing and wallet

```sh
boatr billing --all
boatr billing plan
boatr billing portal
boatr wallet status --org team-name
```

`billing plan TIER`, `billing extra-starts STATE` and `billing cancel` require
`--yes` to change the plan. `wallet pay DOLLARS` returns a checkout link.
`wallet auto-top-up DOLLARS` enables automatic charges to the saved card;
use `off` to stop them. Run `boatr login` again to grant `billing.write`
for changes.

## AI credentials

```sh
boatr ai profiles
boatr ai profile new work
boatr ai profile set-key work openai-api-key < provider-key.txt
boatr ai accounts openai-api-key --profile work
boatr ai proxy
boatr ai usage ID --days 7
boatr ai block ID
boatr ai unblock ID
```

Use `ai profile --help` for defaults, custom APIs and organization access.
Credential administration requires `BOAT_API_KEY` with `account.admin`.
Omit the key value to read it from stdin. `ai sign-in antigravity ID`
starts the sandbox's Google sign-in flow.

## API keys

```sh
boatr api-key list
boatr api-key create worker --ttl 7d --actions exec,file.read --sandbox ID
boatr api-key usage KEY_ID --verbose
boatr api-key rotate KEY_ID
boatr api-key revoke KEY_ID
```

Use `--preset read-only` or `--preset ci` instead of individual actions.
Creating, rotating and revoking require an administrator `BOAT_API_KEY`.
Creation and rotation print the new secret once on stdout, or in the
`secret` field with `--json`. Lists show metadata only.

## Network policies

```sh
boatr new --network allow --allow github.com --allow '*.githubusercontent.com'
boatr network get ID
boatr network set ID deny --wait
boatr network set ID --inbound boat-only --allow-from me
boatr network set ID --add-https-allow-from me
boatr network set ID environment
```

`new` and `fork` accept network settings at provisioning time. `network set`
keeps omitted settings. `--allow-from` and `--https-allow-from` replace lists;
use their `--add-` variants to append. `boat-only` restricts direct access,
including SSH. Check the enforcement status before relying on a policy.
Run `boatr login` again to grant `network.write` for changes.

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

## Environments

Use `env new NAME --safe-for-third-parties true` to withhold credentials.
`env set NAME --network deny` changes the default network policy.
`env access NAME --org TEAM` shows member access; `--only alice@example.org`
replaces the allowlist.

Use `boatr env` to configure named environments. If you signed in before
environment support was added, run `boatr login` again to grant
`environment.read` and `environment.write`. Boat also grants access to
secret values when these permissions are combined. `env info` shows
variable names and secret file paths without their contents, even with `--json`.

```sh
boatr env list
boatr env new dev
boatr env set-var dev MODE=development
printf '%s' "$TOKEN" | boatr env set-var dev TOKEN
boatr env set-file dev .env --from .env.local
boatr env add-repo dev owner/project --branch main
boatr env info dev
boatr new --environment dev
```

`boatr env set dev --help` lists injection settings. When
`--safe-for-third-parties` is true, sandboxes withhold repositories,
secrets and credentials even if their individual settings are enabled.
Configuration changes create new versions. Apply the latest to a single
sandbox with `boatr env upgrade dev --sandbox ID`, or omit `--sandbox` to
upgrade every sandbox using that environment.

## Organizations

`org transfer MEMBER` transfers ownership and makes you a member.
`org migrate --yes` moves personal sandboxes into the organization and
ends your personal plan. `org delete --yes` deletes an organization with
no other members. Use `--org ID` to explicitly select the target.

```sh
boatr org list
boatr org status
boatr org switch team-name
boatr org members --org team-name
boatr org invite teammate@example.org --org team-name
boatr org default-visibility private --org team-name
boatr org switch personal
```

`org switch` changes the account-wide billing default. Use `--org` or
`BOAT_ORG` to override it for a command or shell. `org create NAME` creates
a shared organization. Membership and settings changes require appropriate
organization permissions. Team administration uses Boat's CLI endpoints;
use an admin API key if your OAuth grant does not permit those actions.

## Sharing

`boatr share ID` grants access to the paying organization's members. Boat
permanently removes personal credentials and may require a stop and resume.
`boatr unshare ID` makes the sandbox private again.

```sh
boatr snapshot share dev
boatr snapshot shares dev
boatr snapshot unshare dev shr_example
```

The first command prints a code once. Anyone with it can use `boatr new
--from CODE`. Revoke by share ID to prevent future deployments. Existing
copies remain.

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

`stop ID --exact` and `snapshot ID NAME --exact` compare all files with
disk. Check a previous stop with `stop ID --status STOP_ID`. When restoring
with `--no-env`, `--keep-files` retains environment files. Use `fork
ID --no-snapshots` to disable snapshots on the copy. `delete --label
KEY=VALUE --yes` deletes every matching sandbox; inspect `list --label
KEY=VALUE` first.

```sh
boatr new --name dev --ttl 3600 --label project=api
boatr rename ID dev-api
boatr extend ID --hours 2
boatr stop ID
boatr resume ID
boatr fork ID
boatr delete ID --yes
```

Use `--wait` on `new`, `fork` or `resume` to wait for readiness. Otherwise
these commands report the requested operation without waiting. `--fail-fast`
requires immediate capacity. Pass `-e KEY=VALUE` to override variables.

```sh
boatr new --file config=./config --setup-file setup.sh --host 3000 --wait
boatr new --count 3 --no-monitoring --no-snapshots
boatr recover ID
```

`recover` starts recovery of an unreachable sandbox. If its machine is
gone, Boat restores the last snapshot and later writes may be lost.
Use `boatr info ID` to check state. Deletion permanently removes the sandbox and snapshots.

`extend` sets the **remaining** lifetime from now. Use `--hours` for whole
hours, `--ttl` for seconds, or `--no-auto-stop` to disable the deadline.

### Finding sandboxes and checking costs

`boatr list` now shows running sandboxes by default. Use `--all` for the
previous all-state view. Combine state groups with `--filter`: `r` running,
`s` stopped, `p` pending, `t` stopping and `e` error. Repeat `--label` to
require multiple labels. Label and retention filters search every state
unless you also pass `--filter` or `--state`.

```sh
boatr list --filter sr --name-prefix dev --limit 10
boatr list --label project=api --cost
boatr usage ID --since 2026-01-01T00:00:00Z
boatr limits --all
```

`--cost` shows this month's list price. `usage` reports billable time with
the machine-size multiplier already applied. For existing OAuth sessions,
run `boatr login` again to grant `sandbox.update` for rename and extend,
and `account.read` for limits.

Generate shell completions with `boatr completions zsh` (also bash, fish,
PowerShell and Elvish).
