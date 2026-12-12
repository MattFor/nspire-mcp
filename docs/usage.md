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
| `read_document`                      | What a `.tns` document contains, page by page (long ones cut, see below) |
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

`read_document` cuts a reply at about 24 000 bytes, so a long document does not fill the agent's context. The
page that crosses the limit is cut short, and the pages after it are left out; `truncated` says which. Pass
`page` (for example `"1.2"`) for one page, cut the same way. Add `full: true` for all of the document, or of
that page.

## Time limits

Many MCP clients give up on a call after 60 s, and a call they give up on would still hold the calculator. So
every call ends sooner, with an error that says what happened and what to do next:

- A call stops when the calculator has said nothing for 40 s (it may show a dialog, run a program or sleep).
- A call stops 50 s after it came in. Calls that move a file (`download_file`, `upload_file`, `read_document`,
  `write_python_program`, `write_notes`) are exempt once its data moves. When the request carries a
  `progressToken` in `_meta`, they send `notifications/progress` in bytes (`progress`, `total`), at most one a
  second: a client that resets its timeout on progress waits for a transfer longer than its timeout (the
  handheld moves about 270 KB/s, so 16 MB take a minute).
- Calls run one at a time. A call that waits 8 s for the one before it fails with "An earlier call still uses
  the calculator".
- A cancelled call stops at once and frees the calculator for the next one.
- `press_keys` and `type_text` take at most 150 keys a call: keys go 250 ms apart. When one stops early, its
  message says how many keys reached the handheld, so that they are not sent twice.

An embedding program can change these with `NspireServer::with_limits`.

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
