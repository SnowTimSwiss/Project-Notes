# Rust version parity with Electron 26.8.3

Legend: ✅ complete · 🟡 partial · ⬜ open

## Data and compatibility
- ✅ Vault format v2 (spaces, notebooks, sections up to depth 3, pages, ordering, colors)
- ✅ Per-device stroke chunks (`.strokes/`); reads older pages with strokes stored in page JSON
- ✅ Conflict copies, atomic writes, trash, Nextcloud placeholders
- ✅ `settings.json` in the same location (`~/.config/Project Notes`, `%APPDATA%\Project Notes`); unknown fields are preserved
- ✅ JSON written like `JSON.stringify` (integers without `.0`)
- ✅ `localStorage` settings (column widths, pen color, per-page viewport, theme, “ask first,” hidden notices, update “Later”) are stored under `ui` in `settings.json`. On first launch, settings from the Electron version are migrated from Chromium LevelDB (`Local Storage/leveldb`, `.log`, and Snappy tables); verified with a real Chromium profile

## Interface
- ✅ Ribbon: tabs, search field (visual only), quick access, status, dark mode, collapse
- ✅ Home / Draw / Insert / View tabs with all groups (visual only); tools, colors, shapes, backgrounds, and zoom work
- ✅ Notebook column: locations, notebooks, sections, groups, rename, colors, trash, drag and reorder, context menus
- ✅ Page list: open, create a page below the current one, rename, reorder, move a page to another section
- ✅ Collapse columns and resize them
- ✅ File view (information, locations, assistant profiles, keyboard shortcuts)
- ✅ Notice bar, welcome screen, confirmation dialogs
- ✅ Search with result list (umlaut/typo tolerant, separate thread), tag overview, link picker (`@` and Ctrl+K), PDF import dialog
- ✅ Updates like `main/updater.ts`: GitHub releases, `latest(-linux).yml`, SHA-512, download progress; Windows installs on exit or “Restart now,” deb/rpm via `pkexec` with root verification, Flatpak/other packages only show a notice. Bottom-left notice like `UpdateBanner.tsx`. Tested with a local release server (AppImage and deb)

## Page
- ✅ Ruled/grid/dotted backgrounds, pan, zoom (Ctrl+wheel, pinch), scrollbars
- ✅ Ink: pressure-sensitive pen, highlighter, eraser (including eraser tail), lasso, palm rejection (700 ms)
- ✅ Draw shapes, move/resize selections, marquee, duplicate, layers, delete, undo/redo
- ✅ Rendering: text blocks (rich text, lists, tags), tables, shapes, images, files, audio (visual only)
- ✅ **Text editor** in text blocks and table cells: caret, selection (mouse, double/triple-click, Shift+arrows, Ctrl for words), typing, IME, copy/cut/paste (with formatting within the app; web addresses become links), per-editor undo
- ✅ Formatting through ribbon and keyboard: bold/italic/underline/strikethrough, color, highlight, size (including Ctrl+< / >), styles, clear formatting, lists, indent (Tab), alignment, tags (Ctrl+1–5)
- ✅ Electron-like behavior: tags carry over when a line wraps (completed → open), Enter on an empty tagged line/list item ends the sequence, `- ` / `1. ` creates a list, clicking a checkbox toggles it, empty new text blocks disappear, one undo entry per edit
- ✅ Click links (web links open in the browser; `note://` opens a page/section/notebook)
- ✅ Zoomed text is reflowed sharply instead of stretched; superscript/subscript alignment is correct
- ✅ `@` link picker; resize table rows/columns with the handle, adjust column widths
- ✅ Display PDF pages (hayro, separate thread, √2 resolution steps, cache only near visible content, inverted in dark mode)
- ✅ Open attachments on double-click (with confirmation for executable files); paste files and images from the clipboard onto the page
- ✅ Audio: play recordings from the old version (WebM/Opus from Chromium), player like Chromium `<audio>` (play/pause, seek, time), new recordings in Ogg/Opus (also plays in the Electron version), duration badge, recordings go to the start page, confirmation on close
- ✅ Chromium-like audio controls: click to mute, hover to show volume slider; ⋮ menu with “Download” (system dialog) and playback speed 0.25–2 with preserved pitch (WSOLA, like `playbackRate`). Without a sound card in the container, only controls and time-stretching (test) were checked, not listening
- ✅ Video (new, not in the Electron version): insert with a button, drag and drop, or paste; plays on the page with play/pause, seek, volume, speed, and download. MP4/MOV with H.264 or H.265 (8/10 bit), WebM/MKV with VP9; sound in AAC or Opus. Decoded in software by pure Rust libraries on separate threads, streamed from disk (a protected section has to be decrypted into memory first). Not supported: AV1, VP8, HDR tone mapping, other audio codecs (silent). Files the app can't play are inserted as attachments with a note explaining why
- ✅ Added `libxkbcommon-x11` package dependency (without it, winit does not start under X11)
- ✅ Insert files with a button (system dialog, multi-select) or drag and drop at the drop target; PDF prompt (printout / printout + file / attachment), images resized to 860 px, spacing like `insert.ts`
- ✅ Insert and display SVG images (resvg, sharp rasterization)

## Platforms
- ✅ Pen on Wayland and Windows (winit 0.31: pressure, eraser)
- ✅ Pen on X11 through XInput2 (own background connection): pressure from “Abs Pressure,” eraser tail, side buttons, duplicate mouse events suppressed. Tested with a simulated device, not yet with a real Wacom/libinput tablet. For devices with unusual names: `PROJECT_NOTES_PEN_DEVICE=<substring>`
- ✅ Recovery after a GPU reset (`main/display.ts`): robust OpenGL context, `glGetGraphicsResetStatus` before each frame; also rebuild on resume from standby (immediately and after 2 seconds) and with F5. Rebuild means a new context, canvas, and renderer; font atlas, images, PDF pages, icons, and ink are uploaded again (verified pixel-identical after F5). A real driver reset could not be triggered here without a GPU
- ✅ File watcher: changes from other devices reload the open page (with a notice and conflict copy if there are unsaved changes), stroke chunks, and tree; own writes are ignored
- ✅ Single instance: a second launch forwards arguments and brings the window to the front; double-clicking a `.projectnotes` file imports it
- ✅ File associations: `.projectnotes` and note files (MIME types on Linux, registry on Windows)
- ✅ Export/import `.projectnotes` archives (byte-compatible, protects against paths outside the archive)
- ✅ Native file dialogs (open, save, folder) without blocking the window
- ✅ PDF export (page, section, notebook): same drawing code into an invisible GPU image, A4 pages, JPEG 92, PDF structure like `main/pdf.ts`
- ✅ AI assistant: panel (history, expandable tool rows, shortcuts, model selection, “ask first,” confirmation card, “undo”), all 24 tools, Ollama and OpenAI-compatible services, rasterization through the offscreen surface, handwriting transcripts (`.ink.json`), Office editing, “Test connection” and “Test assistant.” Tested with a mock Ollama server, not a real model yet
- ✅ Updater-compatible packages (`rust/packaging/`): deb/rpm with `latest-linux.yml` (`linux/build.sh`), NSIS installer with `latest.yml` (`windows/installer.nsi`, `build.ps1`), Flatpak using the Freedesktop SDK (`flatpak/`). Same package name, path (`/opt/Project Notes`, `%LOCALAPPDATA%\Programs\project-notes`), registry GUID, and filenames as electron-builder, so the Electron version can update to this one. Migration from an Electron deb (using its actual scripts) was tested; NSIS was built with makensis on Linux but not run on Windows
- ✅ Release workflow builds the Rust version; separate workflow for build and tests (Linux, Windows)
