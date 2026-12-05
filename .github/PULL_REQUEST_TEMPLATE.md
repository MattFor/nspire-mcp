## What and why

<!-- What the change does and the problem it solves. Link the issue if there is one. -->

## Checklist

- [ ] `cargo fmt --check` and `cargo clippy --locked --all-targets -- -D warnings` pass
- [ ] `cargo test` passes, with tests for new behaviour; a changed tool list is reviewed in `tests/snapshots/tools.json`
- [ ] The hardware test, if run, only touched `/nspire-driver-test-mcp*` folders (say which model and OS)
- [ ] User-visible changes noted under `## [Unreleased]` in `CHANGELOG.md`
