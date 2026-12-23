# Project Notes

[Contributing](CONTRIBUTING.md) · [AI disclosure](AI_DISCLOSURE.md) · [License: GPL-3.0-or-later](LICENSE)

Project Notes is a desktop note-taking app in the spirit of OneNote. You get an open canvas instead
of fixed page margins, pen and keyboard work equally well, and every note is a readable file in a
folder you choose. That makes syncing easy with Proton Drive, Nextcloud or anything similar.

There's also a built-in assistant. It reads typed text, handwriting, inserted PDF pages and
attached Office files, and it can create and edit pages for you. It runs entirely on your own
machine via [Ollama](https://ollama.com), or through any OpenAI-compatible API.

> **Status:** This is a personal project. I build Project Notes for myself, use it every day and
> keep it open source in case someone else finds it useful. I work on it in my spare time, so
> things can take a while. Issues, ideas and pull requests are still very welcome. The file
> format and features may change, so please keep backups of notes you care about.
>
> **Language:** The interface is available in English and German. Choose a language during
> first-time setup, or change it later in the app.

## Features

- **Open canvas** with zoom and pan, and a ruled, grid, dotted or blank background. Text stays on
  the lines at every zoom level.
- **Pen** with pressure sensitivity, plus highlighter, eraser and lasso.
- **Blocks** for text (bold, italic, headings, lists, indentation, colours), tables, shapes,
  images, PDF pages, file attachments and audio recordings.
- **Fonts** per selection: sans, serif, monospace and handwriting. They ship with the app, so text
  wraps the same way on every device.
- **Tags and tasks:** mark a line as a task with a clickable checkbox, or as important, question,
  idea or definition (from the ribbon or with Ctrl+1…5). The *Overview* button collects every open
  task and tag across all notebooks.
- **Links** between pages: type `@` and pick a page, just like mentioning someone in a chat.
- **Full-text search** across the whole vault, including transcribed handwriting. Optionally, the
  app transcribes handwriting in the background while you're idle (off by default). You choose the
  model; *Automatic* only uses one on your own computer.
- **Assistant** in the right-hand column. Ask it questions, let it search or let it make changes
  (more below).
- **Undo** for everything the app does, including whatever the assistant changed.
- **Version history** per page: right-click a page to restore an earlier state or open it as a copy.
- **Password protection** for single sections (right-click a section). See below what it does and
  doesn't cover.
- **Automatic backups**, daily or weekly, of each storage location (*File → Storage locations*,
  off by default).

## How notes are stored

Notebooks, sections and pages are plain folders and files:

```
Vault/
  Maths/                     ← notebook      (.notebook.json: order, colour)
    Calculus/                ← section       (.section.json)
      Derivatives.page.json  ← page
      Derivatives.ink.json   ← recognised handwriting (derived, safe to delete)
      .strokes/<page-id>/    ← the page's strokes, in chunks of 250 strokes, plus deletion markers
      assets/                ← images, PDFs, attachments, content-addressed
      .history/<page-id>/    ← earlier versions of a page (safe to delete)
  .trash/                    ← deleted items, by timestamp
```

Since version 2 of the file format, strokes are no longer stored in the page file itself but in
small chunk files under `.strokes/`. When you pause writing, your sync client only has to upload a
few KB instead of the whole page. Every device writes new strokes into its own chunks, so two
devices don't get in each other's way. Erased strokes are also noted in a small per-device
`.deleted` file, so a late sync can't bring them back. Pages in the old format still open normally and are
converted the next time they're saved.

Pages **must** be inside a section. A file placed directly in a notebook folder won't show up in
the app. All writes are atomic, and if the same page was changed on two devices, the app creates
a conflict copy instead of overwriting anything.

While you edit, the app keeps the previous state about every ten minutes. Versions are thinned out
over time (all from the last day, then one per day, then one per week) and are left out of
exported notebooks.

A **storage location** is one such `Vault/` folder. You can add several, for example one in
Nextcloud and one on a company server (*File → Storage locations*). Notebooks from all locations
appear in one list, grouped under the name of their location. You can move pages between
locations, and you can drag whole notebooks onto another location in the left column, even from
a local folder into Nextcloud.

If a folder can't be reached right now, it's shown as *unreachable* and never silently recreated.
Removing a storage location only takes it off the list. The files stay where they are.

**Updates:** New versions download in the background. On Windows they're installed when you quit. With deb and rpm you'll see an "Install and restart" notice, and since
that needs root, your system asks for your password. Flatpak updates come through your software
manager and Nix installs through your flake, so the app doesn't check for them.

**Password protection:** A protected section is encrypted on disk: pages, handwriting, images,
attachments, recordings and version history (XChaCha20-Poly1305, with the key derived from your
password using Argon2id). Backups, exports of whole notebooks and your sync service only ever see
the encrypted files. The section stays unlocked until you lock it or quit the app. While it's
locked, its pages can't be opened or searched. The assistant never sees protected sections, and
background transcription only reads them with a model on your own computer.

What it does **not** do:

- Page titles, folder names, file sizes and dates stay readable.
- If you forget the password, the content is gone. There is no recovery.
- Older unencrypted copies stay where they already are: the app's trash, earlier backups, your
  sync server's file versions. Empty or delete those yourself.
- PDF exports are not encrypted. Opening an attachment in another program writes a decrypted copy
  to a temporary folder, which is removed when you lock the section or quit. Audio is recorded to a
  temporary file first.
- It hasn't had an independent security review.

**Export:** Right-click a notebook, section or page and choose *Export as PDF*. A notebook can
also be exported as a single `.projectnotes` file for sharing or backup. Double-click such a file,
or use *Import notebook* in a storage location's menu, to add it as a new notebook.

**Nextcloud placeholders:** When the Nextcloud client opens a page it just downloaded, it
shouldn't end up in a text editor. That's why the deb, rpm and Flatpak packages associate the
files in your notes folder with Project Notes. If the app is already running, nothing else
happens.

## The assistant

You can set it up under *File → Assistant*. Each model is a **profile** with an address, a
protocol, a key and a model name. You can create as many as you like and switch between them in
the chat.

| Source | Address | Protocol |
|---|---|---|
| Ollama on this machine | `http://localhost:11434` | Ollama |
| Ollama Cloud | `https://ollama.com` + key | Ollama |
| Groq, OpenRouter, Mistral … | e.g. `https://api.groq.com/openai/v1` + key | OpenAI-compatible |

To run it locally, all you need is `ollama serve` and a model that supports tool use and vision,
for example `ollama pull gemma4`. Each profile has two model slots, because the best model for
tool use is rarely also the best one for images.

The assistant always tries the cheapest option first. It starts with a page's text outline, then
looks at stored handwriting, then at a PDF's text layer, and only falls back to an image when
nothing else works. Handwriting is recognised once and remembered in `<page>.ink.json`, and it's
only recognised again when the strokes change. Everything the assistant does is listed in the
chat history (click to expand), and every answer that changed something has an **"undo"** link.

**Privacy:** API keys are only ever sent to the provider they belong to. The assistant
can't access anything outside your vault folder. If you use a cloud provider, the content it reads
is sent to that provider. With local Ollama, nothing leaves your computer.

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

## Installation

Ready-made packages (rpm, deb, Flatpak and a Windows installer) are attached to each
[GitHub release](https://github.com/SnowTimSwiss/Project-Notes/releases).

On Nix or NixOS, run it straight from the repository, or add the flake to your configuration:

```bash
nix run github:SnowTimSwiss/Project-Notes
```

From version 27 on, Project Notes is written in Rust instead of Electron. Your notes, settings
and the update path stay the same: an installed 26.x updates itself to 27 like any other update.
The new version starts about three times faster, needs half the memory and its packages are
around 15 times smaller (see [the measurements](rust/progress/BENCHMARK.md)).

## Development

The app lives in [`rust/`](rust/README.md). You need a current Rust toolchain; on Linux also the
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

Where things live:

- `rust/core/`: data model, vault, search, tags, archive, assistant providers, Office formats
- `rust/app/`: window and pen input, user interface (egui), GPU ink, PDF, audio, updater
- `rust/packaging/`: deb, rpm, Windows installer and Flatpak; `flake.nix` in the root builds the Nix package
- `rust/PARITY.md`: feature-by-feature comparison with the Electron version
- `flatpak/`, `build/`: desktop file, metainfo, MIME types and icons used by the packages

Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## AI disclosure

A large part of this codebase was written with AI coding assistants. I direct the work, review
the changes and test them. More in [AI_DISCLOSURE.md](AI_DISCLOSURE.md).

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
