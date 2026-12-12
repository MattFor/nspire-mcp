---
name: nspire
description: Use a TI-Nspire calculator through the nspire-mcp tools. Use when the user mentions their TI-Nspire or calculator, wants a program, notes or another document put on it or read from it, wants to see its screen or press keys on it, or wants it backed up.
---

# TI-Nspire

The nspire-mcp tools reach a TI-Nspire handheld over USB. Calculator paths are absolute (`/` is "My Documents"), documents are `.tns` files, and every tool opens the calculator for that one call, so other programs share it in between.

## Rules

- Exam mode belongs to the user and their teacher. Never try to leave Press-to-Test or change its settings, by file or by keys; the server refuses `Exit Test Mode.tns` in any spelling, and a refusal is final.
- Delete or overwrite only what the user asked for or what you created in this session. `overwrite: true` and `delete_file` are for those cases alone.
- Local files: pass absolute paths you were given or chose with the user; the server writes nowhere else.
- No operating system installs exist in these tools; send OS updates back to the user and TI's software.

## Put a Python program on the calculator and run it

1. `write_python_program` with a name made of letters, digits and `_`. Python needs a CX II (`calculator_info` family `cx_ii`).
2. Open it on the handheld. If a "Document Received" dialog shows (it can appear on the next `HOME`), `ENTER` on its Open button opens the document. Otherwise `press_keys ["HOME", "TWO"]` opens Browse: it appears a few seconds later, so take a screenshot before any other key (an extra `ENTER` can land on New and create a document). Move with `DOWN`/`UP`; `RIGHT` expands a folder and steps into it; `ENTER` on a document opens it.
3. Run it from the editor's menu: `MENU`, then the digit shown beside Run, then the digit beside Run in the submenu. The menu works where `CTRL_R` did nothing in testing.
4. Prefer programs that print text. A program that draws and then waits (`ti_plotlib`'s `show_plot()`, a `get_key()` loop) can leave the handheld not answering USB at all: no screenshot, no file listing, and key presses are accepted but change nothing (seen for over ten minutes on a CX II-T CAS, OS 6.4). Tell the user before you run one; someone may have to press a key on the handheld.
5. `screenshot` until the output appears. Run saves the document first and the handheld can stay busy for a while, ignoring keys; wait with screenshots rather than pressing more keys. Report what the screen shows, not what you expected.

A module for other programs to `import` is `write_python_program` with `module: true` (saved in `/PyLib`).

## Drive the handheld

- **Screenshot after every few keys.** The handheld redraws late: opening a document shows an hourglass for several seconds. When the screen looks unchanged, take one more screenshot before pressing anything else, so keys never land on a screen you have not seen.
- A key that means nothing where the focus is leaves the screen as it was: `UP` or `TAB` on the home screen's app icons, `RIGHT` in the Scratchpad column, `DOWN` past the end of a list. Pick another key from what the screenshot shows.
- Read menus and dialogs from the screenshot; menu entries are chosen by the digit or letter beside them.
- `ESC` closes a menu or dialog; `HOME` returns to the home screen. End a session on the home screen, as you found it.
- `type_text` types plain expressions and answers to `input()`; it has no key for `_ [ ] { } # !`, so programs go in with `write_python_program`.
- If the screen stops changing for a minute, stop pressing keys and ask the user to look at the handheld.

## Read and back up documents

- `read_document` returns a document's pages: Notes text, Python, Lua and TI-Basic source, Calculator history, spreadsheet cells and variables. Graphs come back as the app name only.
- A long document comes back cut, and `truncated` says what was left out. Ask for the next page with `page: "1.4"`; add `full: true` only when the user wants all of it.
- Back up: `list_files` with `recursive: true`, create the matching local folders yourself, then `download_file` each file into its folder. Restore one document with `upload_file`.

## Troubleshooting

Every error message says what to do next; follow it. The usual ones:

- No calculator: it is unplugged, switched off or asleep (it leaves USB when it sleeps). Ask the user to plug it in and press a key.
- Permission denied: a udev rule is missing; the message has the commands, which the user runs (they need root).
- Busy: another program holds the calculator (TI's software, another `nspire` command, the file manager). Retry when it is done; the nspired daemon shares the calculator between programs.
- Stopped calls: a call ends after 40 s of silence from the calculator or 50 s in all, before the client gives up. Take a screenshot (a dialog or a running program holds it up; `ESC` closes a dialog), then retry with less work in one call. `press_keys` and `type_text` take at most 150 keys a call; when one stops early, it says how many keys reached the handheld: never send those again.
- Several calculators: pass `device` with an index, port, ID or name from `list_calculators`.
- Storage full: `calculator_info` shows free space; ask the user what may be deleted.
