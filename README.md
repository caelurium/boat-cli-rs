# boatr

An independent Rust CLI for Boat sandboxes, built on boat-sdk-rs.

Run locally with `cargo run --locked -- --version`.

## Releases

Set `RELEASE_PLEASE_TOKEN` to a fine-grained token scoped to this repository
with read/write access to Contents, Issues and Pull requests. Release Please
uses it to open release PRs that trigger CI. Merge a release PR to publish
the GitHub release and upload macOS and Linux binaries for ARM64 and x86-64.
To retry packaging, run the Release workflow with the existing `vX.Y.Z` tag.

After the first release syncs to [the Homebrew tap](https://github.com/ch55secake/homebrew-tap),
install with `brew install ch55secake/tap/boatr`.
