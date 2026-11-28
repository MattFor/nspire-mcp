# Nspire MCP

[![CI](https://github.com/MattFor/nspire-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/MattFor/nspire-mcp/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<!-- TODO(user): version badge once there is a release. -->

MCP server that lets AI agents use a TI-Nspire calculator: files, documents, Python programs, screenshots and key presses.

<!-- mcp-name: io.github.MattFor/nspire-mcp -->

## Features

- Files on the calculator: list, download, upload, create and delete folders, rename, copy, delete.
- Documents read page by page: Notes text, Python, Lua and TI-Basic source, Calculator history,
  spreadsheet cells and stored variables.
- Python programs (and `/PyLib` modules) and Notes documents written from plain text.
- Screenshots returned as images the agent can see, plus key presses and typing on the handheld.
- Built on [nspire-driver](https://github.com/MattFor/nspire-driver): goes through its `nspired` daemon when
  that runs, so the calculator stays mounted and usable by other programs, and opens USB directly otherwise.
- Safe by design: no operating system installs, no recursive deletes, nothing overwritten without
  `overwrite: true`, local files touched only at the absolute paths the agent passes, and every attempt to
  create `Exit Test Mode.tns` (the document that ends Press-to-Test) refused.
- A [Claude Code skill](skills/nspire/SKILL.md) with workflows for agents.

## Requirements

- Linux. <!-- TODO(user): other platforms once nspire-driver supports them. -->
- A TI-Nspire with a USB link (classic or CX II family); Python needs the CX II. Tested on a CX II CAS with
  OS 6.4; the other models run against nspire-driver's simulator.
- Permission to open the calculator: nspire-driver's udev rule (`packaging/udev/70-ti-nspire.rules`). Without
  it the tools answer with the rule and the commands that install it.
- Optional: `nspired` from nspire-driver, to share the calculator with the file manager and other programs.

## Install

Build from source with Rust 1.88 or later. nspire-driver must sit next to this repo:

```sh
git clone https://github.com/MattFor/nspire-driver
git clone https://github.com/MattFor/nspire-mcp
cargo install --locked --path nspire-mcp
```

<!-- TODO(user): release binaries or crates.io once the nspire-driver crates are published. -->

## Usage

`nspire-mcp` speaks MCP over stdin and stdout and takes no arguments; MCP clients start it.

### Claude Code

```sh
claude mcp add nspire -- nspire-mcp
mkdir -p ~/.claude/skills && cp -r nspire-mcp/skills/nspire ~/.claude/skills/
```

The second line installs the skill, which teaches the agent the workflows and the rules below.

### Other MCP clients

```json
{
  "mcpServers": {
    "nspire": { "command": "nspire-mcp" }
  }
}
```

### Tools

| Tool                                 | What it does                                                             |
| ------------------------------------ | ------------------------------------------------------------------------ |
| `list_calculators`                   | Connected calculators with the index, port, ID and name `device` accepts |
| `calculator_info`                    | Model, OS version, storage, RAM, battery, screen size                    |
| `list_files`                         | A folder's documents and folders, optionally everything below it         |
| `read_document`                      | What a `.tns` document contains, page by page                            |
| `download_file`                      | Copy a file from the calculator to this computer                         |
| `upload_file`                        | Send a `.tns` document to the calculator                                 |
| `write_python_program`               | Save Python source as a Python document (or a `/PyLib` module)           |
| `write_notes`                        | Save plain text as a Notes document                                      |
| `create_folder`, `delete_folder`     | Create a folder, delete an empty one                                     |
| `delete_file`, `rename`, `copy_file` | Delete, move or rename, copy                                             |
| `screenshot`                         | The screen as a PNG image                                                |
| `press_keys`, `type_text`            | Press named keys, type text through the keypad                           |
| `list_keys`                          | Every key name `press_keys` accepts                                      |

Every tool that uses a calculator takes an optional `device` (index, USB port, ID or name) for when several
are connected, chosen by the same rules as nspire-driver's own tools. Each call opens the
calculator and closes it again, so other programs can use it between calls.

### Safety

- No tool installs an operating system.
- `upload_file`, `write_python_program`, `write_notes`, `rename`, `copy_file` and `create_folder` refuse any
  target whose name reads "Exit Test Mode" (any case, spacing or folder, with or without `.tns`): with that
  document TI's computer software ends Press-to-Test, and an agent must not.
- Existing documents and local files are replaced only with `overwrite: true`; folders are deleted only when
  empty.
- `upload_file` reads and `download_file` writes only the absolute local path given in the call (or a file
  inside the folder given); `~` is not expanded and nothing is globbed.

## Building

```sh
cargo build --release
cargo test
```

The tests drive every tool through an in-memory MCP client against nspire-driver's simulator (a CX II and a
classic CX), including unplugging mid-transfer, full storage and busy calculators. `tests/snapshots/tools.json`
pins the tool list; after a deliberate change, review the diff and accept it with `UPDATE_SNAPSHOTS=1 cargo test`.
The hardware session needs a connected calculator and works only in `/nspire-driver-test-mcp`:

```sh
NSPIRE_HW=1 cargo test --test stdio -- --ignored
```

CI checks out nspire-driver next to this repo, as the path dependencies expect.

<!-- TODO(user): while nspire-driver is private, CI needs a secret NSPIRE_DRIVER_TOKEN with read access to it. -->
<!-- TODO(user): server.json is a draft for the official MCP Registry; it needs a crates.io release first. -->

## License

MIT, see [LICENSE](LICENSE). By [MattFor](https://github.com/MattFor).
