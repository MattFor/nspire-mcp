# Changelog

## [Unreleased]

First release.

### Added

- 17 tools for a TI-Nspire calculator on USB: list, download, upload, copy, rename and delete documents, create and
  delete folders, read documents page by page, take screenshots, press keys and type text.
- `write_python_program` and `write_notes` turn plain text into a Python program (or a `/PyLib` module) or a Notes
  document.
- The calculator stays shared: the server goes through `nspired` when it runs and opens USB directly when it does
  not.
- An `nspire` skill for Claude Code.
- No tool installs an OS, deletes a folder with its contents or writes a document named `Exit Test Mode.tns`.
  Documents and local files are replaced only with `overwrite: true`.
- `download_file` writes through a temporary file and never through a symbolic link left at its name.
