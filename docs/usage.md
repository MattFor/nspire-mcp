# Usage

`nspire-mcp` speaks MCP over stdin and stdout and takes no arguments; MCP clients start it. It goes through
[nspire-driver](https://github.com/MattFor/nspire-driver)'s `nspired` daemon when that runs, so the calculator stays
mounted and usable by other programs, and opens USB directly otherwise. To open the calculator it needs
nspire-driver's udev rule (`packaging/udev/70-ti-nspire.rules`); without it the tools answer with the rule and the
commands that install it.

## Claude Code

```sh
claude mcp add nspire -- nspire-mcp
mkdir -p ~/.claude/skills && cp -r nspire-mcp/skills/nspire ~/.claude/skills/
```

The second line installs the [skill](../skills/nspire/SKILL.md), which teaches the agent the workflows and the
rules below.

## Other MCP clients

```json
{
  "mcpServers": {
    "nspire": { "command": "nspire-mcp" }
  }
}
```

## Tools

| Tool                                 | What it does                                                             |
|--------------------------------------|--------------------------------------------------------------------------|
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

## Safety

- No tool installs an operating system.
- `upload_file`, `write_python_program`, `write_notes`, `rename`, `copy_file` and `create_folder` refuse any
  target whose name reads "Exit Test Mode" (any case, spacing or folder, with or without `.tns`): with that
  document TI's computer software ends Press-to-Test, and an agent must not.
- Existing documents and local files are replaced only with `overwrite: true`; folders are deleted only when
  empty.
- `upload_file` reads and `download_file` writes only the absolute local path given in the call (or a file
  inside the folder given); `~` is not expanded and nothing is globbed.
- That path can be any file the user who runs the server may read or write: the server has no allowed folder.
  An agent can upload a private file to the calculator, or overwrite a local file with `overwrite: true`. If
  your client can run tools without asking, keep these two on manual approval and check each path.
