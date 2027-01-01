<!-- project-notes:agents v3 -->
# Project Notes – Instructions for AI agents

> **For people:** Project Notes created this file for AI agents such as Claude Code. When you
> start an agent in this folder, it can read and edit your notes through your regular subscription,
> without needing an API key in the app. The app updates this file when new versions are installed.
> Delete the first line if you want to customize it; the app will then leave it alone.

## For the agent: What is this?

You are working in a **vault** for the **Project Notes** note-taking app. It is a digital
notebook, similar to OneNote, with infinite pages containing text, pen strokes, images, PDFs,
tables, shapes, audio, and videos. There is no database or server: everything is stored as JSON files in
this folder, often synced through Nextcloud or a similar service.

The person who started you here usually wants one of the following:

- Answer questions about their notes (“What do my analysis notes say about derivatives?”).
- Create summaries, flashcards, or overviews, often as a **new page** in a section.
- Collect open tasks (`data-tag="todo"`) or other tags across notebooks.
- Add to or organize existing pages, or create notebooks and sections.

The app may be running while you work. It detects file changes and displays them automatically;
there is no need to reload or restart it. First inspect the folder structure (notebooks and
sections are just folders), then read the relevant `.page.json` files. Most page content is in
`elements[].html` for text elements.

## Folder structure

```text
<vault>/
  vault.json                    {"v":2,"notebookOrder":[…]}  notebook order
  AGENTS.md, CLAUDE.md          these instructions
  .trash/                       app trash: do not touch
  <notebook>/                   one folder = one notebook
    .notebook.json              {"v":2,"sectionOrder":[…],"color":"#…"}
    <section>/                  one folder = one section (up to 3 levels deep)
      .section.json             {"v":2,"pageOrder":[…],"sectionOrder":[…],"color":"#…"}
      <title>.page.json         a page; the filename is the page title
      assets/                   images, PDFs, files, audio, and videos for these pages (name = hash)
      .strokes/<page-id>/       page pen strokes, stored in chunks
      <subsection>/             …
```

- Order fields (`notebookOrder`, `sectionOrder`, `pageOrder`) contain folder or file names.
  Anything missing from them is appended, so you do not need to maintain these fields.
- The app manages files and folders whose names start with `.`. Read them if needed, but do not
  modify them, except for color and order in the `.json` metadata files.

A folder containing `.locked.json` is password protected: its files are encrypted and you cannot
read them. Do not create, edit, move or delete anything inside it.

## A page (`<title>.page.json`)

```json
{
  "v": 2,
  "id": "01JABCDEF0123456789XYZABCD",
  "title": "Title",
  "created": "2026-12-14T09:30:00.000Z",
  "modified": "2026-12-14T09:45:00.000Z",
  "background": "lines",
  "elements": [ … ],
  "strokes": []
}
```

- `title` is only a copy: the **filename** is authoritative. To rename a page, rename its file.
- `id`: a unique ULID. Use a fresh ULID for each new page. Never give two pages the same ID, and
  do not change the ID of an existing page (its strokes would be lost).
- `background`: `blank`, `lines`, `grid`, or `dots`.
- Coordinates are page pixels: the origin is at the top left, and `y` increases downward.
  Readable content starts around `x = 40, y = 40`. `z` controls stacking order (larger = on top).
- Preserve unknown fields. Leave fields you do not recognize as they are.

### Elements (`elements`)

Each element has a `kind`, a unique `id` (ULID or any unique text), `x`, `y`, and `z`.

| `kind`  | Additional fields |
|---------|-------------------|
| `text`  | `w` (width in px, e.g. 600), `html` |
| `image` | `w`, `h`, `asset`, `naturalW`, `naturalH` |
| `pdf`   | `w`, `h`, `asset`, `page` (page number, starting at 1) |
| `table` | `colWidths` (px per column), `rows` (list of rows, each cell contains HTML text) |
| `shape` | `w`, `h`, `shape` (`rect` `rounded` `ellipse` `triangle` `diamond` `line` `arrow`), `stroke` (color), `fill` (color or `null`), `strokeWidth` |
| `file`  | `asset`, `name`, `size` (bytes) |
| `audio` | `asset`, `duration` (seconds), `created` |
| `video` | `w`, `h`, `asset`, `name`, `duration` (seconds), `naturalW`, `naturalH` (displayed size in pixels) |

`asset` is a filename in the `assets/` folder of the same section.

### Text HTML

A small HTML subset is supported:

- Blocks: `<div>`, `<p>`, `<h1>`–`<h3>`, `<ul>`/`<ol>` with `<li>`, `<blockquote>`, `<pre>`.
- Inline: `<b>`, `<i>`, `<u>`, `<s>`, `<sup>`, `<sub>`, `<code>`, `<a href="…">`, `<br>`.
- Set colors and alignment through `style` (`color`, `background-color`, `text-align`,
  `margin-left`).
- **Tags** on a line: `<div data-tag="todo">Finish worksheet 3</div>`. Allowed tags: `todo`,
  `done`, `important`, `question`, `idea`, `definition`. The app collects them in the Tags panel.
  A completed task uses `data-tag="done"`.

Example text element:

```json
{"kind":"text","id":"01JABC…","x":40,"y":40,"w":640,"z":1,
 "html":"<h1>Derivatives</h1><div>A <b>derivative</b> measures the slope.</div><ul><li>Power rule</li><li>Product rule</li></ul><div data-tag=\"todo\">Worksheet 4</div>"}
```

### Pen strokes

Handwriting is not stored in the page file. It is stored under
`.strokes/<page-id>/<ULID>-<device>.json` as `{"v":1,"strokes":[…]}`. A stroke has the shape
`{"id","tool":"pen"|"highlighter","color","size","points":[x,y,pressure,…],"bbox":[x0,y0,x1,y1]}`.
You may read strokes (for example, to see where something was drawn on the page), but do not
modify them. Handwriting cannot be reliably read as text from these data.

## Agent rules

1. **Create a page:** create `<section>/<title>.page.json` with a fresh `id`, `"v": 2`, `created`
   and `modified` as UTC ISO timestamps, and `"strokes": []`. The title must not contain
   `/ \ : * ? " < > |`.
2. **Edit a page:** read the file, change only the affected elements, update `modified`, and
   write back the complete file. Do not change `id` or `strokes`. Do not remove existing content
   without being asked.
3. **Create a notebook or section:** create a folder. The metadata file is optional.
4. **Delete:** only when explicitly requested. Prefer moving items to `.trash/` over permanent
   deletion.
5. Write valid JSON (UTF-8, no comments). The app cannot open a malformed page.
6. Editing a page while it is open and being edited in the app can cause conflicts. The app will
   create a “(Conflict …)” copy. Prefer editing pages that are not currently being edited.
7. Answer the user in the language they write in.
