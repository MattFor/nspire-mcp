# Changelog

## [1.0.1] - 18:53 CET 19-12-2026

### Fixed

- `cargo install --locked nspire-mcp` works: 1.0.0 did not reach crates.io.

## [1.0.0] - 18:49 CET 19-12-2026

First release.

### Added

- 17 tools for a TI-Nspire calculator on USB: list, download, upload, copy, rename and delete documents, create and
  delete folders, read documents page by page, take screenshots, press keys and type text.
- Keys go 250 ms apart, as TI's software sends them, so a burst cannot restart the calculator. `press_keys` and
  `type_text` take up to 150 keys a call. When a call stops early, it says how many keys reached the handheld, so
  that they are not sent twice.
- Every tool call ends before a 60 s client timeout, with a message that says what happened and what to do. A
  cancelled call frees the calculator at once. When the calculator answers busy, the call tells the agent to try
  again in a few seconds.
- File transfers report progress to clients that ask for it, so a client can wait for a large transfer past its
  own timeout.
- Each release carries a static `nspire-mcp` for x86_64 and aarch64 Linux, with `SHA256SUMS`.
- `cargo install --locked nspire-mcp` installs it from crates.io.
- `read_document` cuts long documents at about 24 000 bytes and says what was left out; `page` and `full: true`
  ask for more.
- `write_python_program` and `write_notes` turn plain text into a Python program (or a `/PyLib` module) or a Notes
  document named after the first 60 characters of its title.
- The calculator stays shared: the server goes through `nspired` when it runs and opens USB directly when it does
  not.
- An `nspire` skill for Claude Code.
- No tool installs an OS, deletes a folder with its contents or writes a document named `Exit Test Mode.tns`.
  Documents and local files are replaced only with `overwrite: true`.
- `download_file` writes through a temporary file and never through a symbolic link left at its name. It is
  marked destructive, because it can replace a local file, so clients ask before it.
- A call that names no calculator while several are connected says so plainly.

[1.0.1]: https://github.com/MattFor/nspire-mcp/releases/tag/v1.0.1
[1.0.0]: https://github.com/MattFor/nspire-mcp/releases/tag/v1.0.0
