# Nspire MCP

[![CI](https://github.com/MattFor/nspire-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/MattFor/nspire-mcp/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/nspire-mcp.svg)](https://crates.io/crates/nspire-mcp)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![MCP Registry](https://img.shields.io/badge/MCP%20Registry-nspire--mcp-blue)](https://registry.modelcontextprotocol.io/v0/servers?search=io.github.MattFor/nspire-mcp)

MCP server that lets AI agents use a TI-Nspire calculator: files, documents, Python programs, screenshots and key presses.

![A TI-Nspire CX II-T CAS showing readme_plot.py in its Python editor, a program an agent wrote through nspire-mcp](docs/images/python-editor.png)

An agent put that program on the handheld with one `write_python_program` call (a name and the Python source),
opened it with `press_keys` and checked the result with `screenshot`.

## Features

- Files on the calculator: list, download, upload, create and delete folders, rename, copy, delete.
- Documents read page by page: Notes, Python, Lua and TI-Basic source, Calculator history, spreadsheet cells, variables.
- Python programs (and `/PyLib` modules) and Notes documents written from plain text.
- Screenshots returned as images the agent can see, plus key presses and typing on the handheld.
- No OS installs, no recursive deletes, nothing overwritten without `overwrite: true`, and no `Exit Test Mode.tns`.

TI-Nspire is a trademark of Texas Instruments. This project is not affiliated with or endorsed by TI.

### What does not work yet

- Only a CX II-T CAS has been tested on hardware. Other models, the time limits and transfer progress have run
  against nspire-driver's simulator only.
- A program that draws and then waits (`show_plot()`, `get_key()`) can block USB until a key is pressed on the handheld.

## Requirements

- Linux, Rust 1.88 or newer, and a TI-Nspire with a USB link (classic or CX II family); Python needs a CX II.
- [nspire-driver](https://github.com/MattFor/nspire-driver)'s udev rule; its `nspired`, if running, shares the calculator.

## Install

```sh
cargo install --locked nspire-mcp
```

Each release also carries a static `nspire-mcp` for x86_64 and aarch64: [docs/install.md](docs/install.md).

MCP Registry name: `mcp-name: io.github.MattFor/nspire-mcp`

## Usage

MCP clients start `nspire-mcp` over stdin and stdout. In Claude Code, with the [skill](skills/nspire/SKILL.md):

```sh
claude mcp add nspire -- nspire-mcp
mkdir -p ~/.claude/skills && cp -r nspire-mcp/skills/nspire ~/.claude/skills/
```

Other clients, every tool and the safety rules: [docs/usage.md](docs/usage.md).

## Building

`cargo build --release`, then `cargo test`. The tests and the hardware session: [docs/install.md](docs/install.md).

## Contributing

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT, see [LICENSE](LICENSE). By [MattFor](https://github.com/MattFor).
