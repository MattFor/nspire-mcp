# Contributing

Bug reports and reports from models other than the CX II-T CAS help as much as code: the issue forms ask for what is
needed.

## Building

Rust 1.88 or newer. The [nspire-driver](https://github.com/MattFor/nspire-driver) crates come from crates.io. To
build against a driver checkout next to this repo, add a `[patch.crates-io]` section for `nspire-link`,
`nspire-tns`, `nspired` and `nspire-sim` with their `path`s.

```sh
cargo build
cargo test
```

The tests drive every tool through an in-memory MCP client against nspire-driver's simulator, so they need no
calculator. `tests/snapshots/tools.json` pins the tool list: after a deliberate change, review the diff and accept it
with `UPDATE_SNAPSHOTS=1 cargo test`.

## Before a pull request

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
shellcheck .github/bump-version && shfmt -d -i 4 -ci -bn .github/bump-version
npx prettier@3.9.6 --check .
cargo deny check
```

Commit messages: imperative, sentence case, no full stop, under 72 characters (`Warn that drawing programs can block the USB link`).
Put formatting-only changes in their own commit and user-visible changes under `## [Unreleased]` in `CHANGELOG.md`.

## Hardware test

`NSPIRE_HW=1 cargo test --test stdio -- --ignored` runs the real binary against a connected calculator. It works only
in `/nspire-driver-test-mcp` and leaves one document in `/nspire-driver-test-mcp-keep`. Back up the calculator first
(`nspire backup`), and never add tests that probe limits on hardware: put such cases in the simulator.

## Releasing

To rehearse a release, run `release.yml` by hand (Actions ▸ Release ▸ Run workflow): it builds every leg and
publishes nothing.
