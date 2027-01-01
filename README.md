# Project Notes

A free note-taking app in the spirit of OneNote, for Windows and Linux. Type anywhere on the page,
draw with your pen right next to it, and keep your notes as ordinary files on your own computer.

[**Download the latest version**](https://github.com/SnowTimSwiss/Project-Notes/releases/latest)

![Project Notes showing a maths page with text, a task list, a table and a hand-drawn graph](docs/screenshot.png)

## What you can do

- **Write and draw on the same page.** The page has no fixed margins. Put text, tables, pictures,
  videos, PDFs, files and audio recordings wherever you like. Videos play right on the page.
- **Use your pen.** Pressure-sensitive, with highlighter, eraser, shapes, dashed and dotted lines,
  and a paint bucket to fill what you've drawn.
- **Stay organised** with notebooks, sections and pages, tasks and tags, links between pages
  (type `@`) and search across everything, including transcribed handwriting.
- **Get things back.** Undo, a version history for every page that you can name and compare, and
  optional automatic backups.
- **Lock a section** with a password.
- **Export** pages, sections or whole notebooks as PDF.
- **English or German**, your choice.

## Your notes stay yours

Every note is a file in a folder you choose. There is no account and no company server. To use your
notes on several devices, put the folder into Nextcloud, Proton Drive or a similar service.

## The assistant

Optional. Ask questions about your notes, including handwriting and PDFs, or let it write and tidy pages for
you. Everything it changes can be undone.

It works with [Ollama](https://ollama.com) on your own computer, so nothing leaves your machine.
You can also connect an online service; then whatever the assistant reads is sent to that service.
Set it up under *File → Assistant*.

## Install

| System | What to get from the [releases page](https://github.com/SnowTimSwiss/Project-Notes/releases/latest) |
|---|---|
| Windows | `Project-Notes-Setup.exe` |
| Debian, Ubuntu, Mint | the `.deb` file |
| Fedora, openSUSE | the `.rpm` file |
| Other Linux | `project-notes.flatpak` |
| Nix, NixOS | `nix run github:SnowTimSwiss/Project-Notes` |

On Windows, deb and rpm the app updates itself.

## Good to know

This is a personal project. I build it for myself, use it every day and share it in case it's useful
to you too. I work on it in my spare time, so things can take a while. Features and the file format
may still change, so **keep backups of notes you care about.** Ideas, bug reports and pull requests
are welcome.

**About password protection:** the content of a locked section is encrypted on disk, but page titles,
folder names, file sizes and dates stay readable. **A forgotten password can't be recovered.** PDF
exports are not encrypted, and older unencrypted copies (trash, earlier backups, your sync service's
old versions) stay until you delete them. An attachment you open in another program is decrypted to
a temporary folder. The protection has not had an independent security review.

## Keyboard shortcuts

| | |
|---|---|
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo |
| `Ctrl+F` | Search |
| `Ctrl+K` | Insert link (or just type `@`) |
| `Tab` / `Shift+Tab` | Indent / outdent |
| `Ctrl+D` | Duplicate selection |
| `Ctrl+0` | Reset zoom |
| `Ctrl+<` / `Ctrl+>` | Smaller / larger font |
| `Ctrl+F1` | Collapse / expand ribbon |
| `Esc` | Clear selection, reset tool, close dialog |

## For developers

The app is written in Rust and lives in [`rust/`](rust/README.md). On Linux you also need the
development files for ALSA, xkbcommon and Wayland (Debian/Ubuntu: `libasound2-dev
libxkbcommon-dev libwayland-dev pkg-config`).

```bash
cd rust
cargo run --release
```

```bash
cd rust
cargo test
```

More: [how notes are stored](docs/how-notes-are-stored.md) · [contributing](CONTRIBUTING.md) ·
[AI disclosure](AI_DISCLOSURE.md)

A large part of this codebase was written with AI coding assistants. I direct the work, review the
changes and test them.

## License

The bundled fonts Inter, PT Serif, JetBrains Mono and Patrick Hand are under the SIL Open Font
License; see the license files in [`rust/app/assets/fonts`](rust/app/assets/fonts).

Project Notes is free and open-source software. You can redistribute it and/or modify it under
the terms of the GNU General Public License as published by the Free Software Foundation, either
version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
[GNU General Public License](LICENSE) for more details.

OneNote is a trademark of Microsoft Corporation. Project Notes is an independent project and is
not affiliated with or endorsed by Microsoft.
