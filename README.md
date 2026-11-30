# Project Notes

[Deutsch](README.de.md) · [Contributing](CONTRIBUTING.md) · [AI disclosure](AI_DISCLOSURE.md) · [License: GPL-3.0-or-later](LICENSE)

A desktop note-taking app in the spirit of OneNote: an open canvas instead of page margins, pen
and keyboard as equals, and everything stored as readable files in a folder of your choice —
Nextcloud, Dropbox or a git repository work fine.

It comes with a built-in assistant that actually knows your notes: it reads text, handwriting,
inserted PDF pages and attached Office files, and it can create and edit pages. It can run
entirely locally via [Ollama](https://ollama.com).

> **Status:** This is a personal project. I build Project Notes for myself and use it every day,
> and I keep it open source in case it's useful to someone else too. There is no roadmap, no
> support promise and no guarantee that a feature you'd like will happen — but issues, ideas and
> pull requests are welcome. The file format and features may still change, so keep backups of
> notes you care about.
>
> **Language:** The user interface is currently German only. Translations are welcome — see
> [CONTRIBUTING.md](CONTRIBUTING.md).

## Features

- **Open canvas** with zoom and pan; ruled, grid, dotted or blank background. Text sits on the
  lines at every zoom level.
- **Pen** with pressure sensitivity, highlighter, eraser and lasso.
- **Blocks**: text (bold/italic, headings, lists, indentation, colours), tables, shapes, images,
  PDF pages, file attachments and audio recordings.
- **Tags and tasks**: mark lines as a task (clickable checkbox), important, question, idea or
  definition (ribbon or Ctrl+1…5). *Overview* in the ribbon collects all open tasks and tags
  across all notebooks.
- **Links** between pages via `@` — like a mention in a chat.
- **Full-text search** across the whole vault, including transcribed handwriting.
- **Assistant** in the right-hand column: ask questions, let it search, let it make changes
  (see below).
- **Undo** for everything the app does — including what the assistant does.

## How notes are stored

Notebook, section and page are folders and files, nothing more:

```
Vault/
  Maths/                     ← notebook      (.notebook.json: order, colour)
    Calculus/                ← section       (.section.json)
      Derivatives.page.json  ← page
      Derivatives.ink.json   ← recognised handwriting (derived, safe to delete)
      .strokes/<page-id>/    ← the page's strokes, in chunks of 250 strokes
      assets/                ← images, PDFs, attachments, content-addressed
  .trash/                    ← deleted items, by timestamp
```

Since version 2 of the file format, strokes no longer live in the page file but in small chunk
files under `.strokes/`. After a pause in writing, Nextcloud only has to upload a few KB instead
of the whole page. Each device writes new strokes into its own chunks, so two devices don't get
in each other's way. Pages in the old format are read normally and converted on the next save.

Pages **must** live inside a section; a file placed directly in a notebook folder does not show
up in the window. Writes are atomic, and if the same page was changed on two devices, the app
creates a conflict copy instead of overwriting anything.

A **storage location** is one such `Vault/` folder. You can add several, e.g. one in Nextcloud
and one on a company server (*File → Storage locations*). Notebooks from all locations are listed
together, each under the name of its location. Pages can be moved between locations, and whole
notebooks can be dragged onto another location in the left column (move, including between a
local folder and Nextcloud).

A folder that is currently unreachable is shown as *unreachable* and is never silently
recreated. Removing a storage location only removes it from the list — the files stay where
they are.

**Updates:** New versions are downloaded in the background. Windows and AppImage install them on
quit. For deb and rpm a notice "Install and restart" appears; since that needs root, the system
asks for your password. Flatpak updates come through your software manager; the app only points
out the new version.

**Export:** Right-click a notebook, section or page → *Export as PDF*. A notebook can also be
exported as a single `.projectnotes` file (for sharing or backup). Double-clicking a
`.projectnotes` file, or *Import notebook* in a storage location's menu, creates it as a new
notebook.

**Nextcloud placeholders:** When the Nextcloud client opens a downloaded page, it should not end
up in a text editor. The packages (deb/rpm/Flatpak) therefore associate the files in the notes
folder with Project Notes; if the app is already running, nothing further happens.

## The assistant

Set it up under *File → Assistant*. A model is a **profile** made of address, protocol, key and
model name; you can create several and switch between them in the chat.

| Source | Address | Protocol |
|---|---|---|
| Ollama on this machine | `http://localhost:11434` | Ollama |
| Ollama Cloud | `https://ollama.com` + key | Ollama |
| Groq, OpenRouter, Mistral … | e.g. `https://api.groq.com/openai/v1` + key | OpenAI-compatible |

For local use, `ollama serve` and a model with tool use and vision are enough, e.g.
`ollama pull gemma4`. Each profile has two model slots, because the best tool-use model and the
best vision model are rarely the same.

The assistant works from cheap to expensive: first the text outline of a page, then stored
handwriting, then a PDF's text layer — and only as a last resort an image. Handwriting is
recognised exactly once and remembered in `<page>.ink.json`; it is only recomputed when the
strokes change. What the assistant does is shown, expandable, in the history, and every answer
that changed something has an **"undo"** link.

**Privacy:** API keys stay in the main process and are never passed to the window. The assistant
cannot access anything outside the vault folder. With a cloud provider, the content being queried
leaves your computer — with local Ollama it does not.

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

Prebuilt packages (rpm, deb, AppImage, Flatpak, Windows installer) are attached to the
[GitHub releases](https://github.com/SnowTimSwiss/Project-Notes/releases).

## Development

Requires Node 20 or newer.

```bash
npm install
npm run dev        # development window with hot reload
npm run typecheck  # tsc --noEmit
npm run build      # electron-vite build
npm run dist       # build packages: .rpm, .deb, AppImage (Linux)
npm run dist:win   # Windows installer
```

Layout:

- `src/main/` – Electron main process: vault, search, file watcher, assistant
- `src/main/ai/` – agent loop, tools, providers, Office formats
- `src/preload/` – preload bridge (`window.notes`)
- `src/renderer/` – user interface (React, zustand)
- `src/shared/` – types and helpers used by both sides
- `flatpak/` – Flatpak metadata

See [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## AI disclosure

A substantial part of this codebase was written with the help of AI coding assistants, under
the maintainer's direction and review. Details in [AI_DISCLOSURE.md](AI_DISCLOSURE.md).

## License

Project Notes is free and open-source software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
[GNU General Public License](LICENSE) for more details.

OneNote is a trademark of Microsoft Corporation. Project Notes is an independent project and is
not affiliated with or endorsed by Microsoft.
