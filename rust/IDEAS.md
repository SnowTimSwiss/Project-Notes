# Ideas and Plans

## Implemented (27.x)

- **Partial eraser** (toggle under Draw → Options): erases only the touched part of a stroke,
  splitting the stroke at the erasure point.
- **Shape recognition** (toggleable): briefly hold a stroke at the end to make a line, circle,
  ellipse, triangle, rectangle, or square. Undo restores the original stroke.
- **Select pen device**: File → Pen (X11). The environment variable is still available.
- **Memory usage** under File → Information.
- **Audio waveform** instead of a plain bar.
- **Drag and drop with space-making**: pages, sections, and notebooks animate out of the way.
  New sections are placed below the current one.
- **API keys in the system keychain** (Windows Credential Manager, Secret Service, macOS). If no
  keychain is available, keys remain in `settings.json`.
- **Provider-specific error messages** (local Ollama, another local server, cloud service).
- **Persistent assistant undo journal** (`ai-journal.json` in the data directory).
- **PDF export**: ink and text are vectors (sharp, searchable, and copyable). Images and shapes
  remain part of the background image.
- **Math typesetting in chat**: `$$…$$` is rendered (fractions, roots, limits, and delimiters).
- **Signed updates** (Ed25519): enabled once a key is configured; see `packaging/update-signing.md`.
- The *page preview* in the page list was briefly implemented, then removed because it took up
  too much space.

## Planned, not yet implemented

### Pressure-sensitive eraser

- Radius = base radius × (0.5 + 1.5 × pressure), smoothed over several events with a moving
  average to prevent flicker.
- The eraser circle under the pen shows the current radius. The mouse uses a fixed pressure of
  0.5, which gives the current radius.
- Partial and full erasers already accept a radius per call (`erase_at`, `cut_stroke`), so only
  the calculation needs to change. Toggle under File → Pen.
- Effort: small (about an hour).

### Tilted highlighter

- **Input**: XInput2 provides the “Abs Tilt X/Y” axes on X11, Windows provides
  `POINTER_PEN_INFO.tiltX/tiltY`, and Wayland provides tablet-v2. winit does not currently pass
  tilt through, so the pen input path would read it directly (as it already does for pressure on
  X11).
- **Storage format**: a point is `[x, y, pressure]`. The highlighter ignores pressure and uses a
  fixed width, so the third value can store width instead: factor = 1 + 1.5 × sin(tilt). Older
  versions read this as pressure and ignore it for the highlighter, preserving compatibility.
- **Later**: implement a true chisel tip (wide across, narrow along the stroke) using the tilt
  direction. This needs a custom outline instead of perfect-freehand.
- Effort: medium, mainly due to platform-specific input.

### Multiple windows

- **Recommended step 1: split view in the same window.** Show one page on each side with a
  movable divider. The canvas is already a standalone widget; this would need a second `Canvas`
  with its own viewport. This should deliver about 70% of the benefit for 30% of the effort.
- **Step 2: a true second window.**
  - Split `State` into shared workspace state (vault, tree, settings, per-page undo) and a view
    for each window (open page, viewport, tool, selection).
  - The shell manages a list of `WindowId → (egui::Context, Painter, view)` entries with shared
    GL contexts, so the ink buffer and textures exist only once.
  - If the same page is open in two windows, they share a `Doc`; changes appear in both
    immediately.
  - Entry point: “Open in new window” in a page's context menu.
- Effort: one to two days for step 1, several days for step 2.

### Presentation mode

- F5 switches to borderless fullscreen (`set_fullscreen`). The ribbon, notebooks, and page list
  disappear, and the page fills the window. Esc exits.
- Navigation: arrow keys and Page Up/Page Down move by screenfuls; reaching the end of a page
  advances to the next page in the section. Presentation remotes send these same keys.
- **Laser pointer**: strokes are not saved and fade after about 1.5 seconds (alpha based on age;
  redraw while anything remains visible). The pointer appears as a glowing red dot.
- The regular pen remains available (annotations are added to the page and can be undone).
- Later, with multiple windows: a presenter view on the second display.
- Effort: about one day.

### Offline handwriting recognition for search

Currently, only the AI assistant can read handwriting, using an image model. Proposal for
recognition without an AI service:

1. **Shared foundation: the index.**
   - Group strokes into lines and words (using temporal order and spacing between bounding boxes).
   - Store the recognized text and its bounding box for each group in the page's ink file.
     Changing the strokes invalidates the group.
   - Search (`pn_core::search`) also searches this text and marks matches with a box on the page.
   - Any recognizer can populate this index, including the existing AI image recognition (whose
     results would then be cached instead of being re-read each time).
2. **Windows**: use the built-in recognizer (`Windows.UI.Input.Inking.InkRecognizerContainer`).
   It works offline and directly on strokes (more accurately than on images); German is supported
   through the language pack, with no download. This is the best first step.
3. **Linux/macOS**:
   - Render each line as a grayscale image with tiny-skia.
   - Run a handwriting model such as TrOCR through the ONNX Runtime (`ort` crate) on a background
     thread.
   - Load the model (roughly 60–300 MB, depending on size) on demand rather than bundling it.
   - German requires a model fine-tuned on German handwriting; evaluate candidates against real
     notes first.
4. Order: build the index and search using AI recognition as the source, then add the Windows
   recognizer, then ONNX.

Effort: large (about a day for the index, one to two days for the Windows recognizer, and several
days for the ONNX approach, including model selection).

## Known issues

- **Canceling the assistant**: an active network request runs until the next data chunk. The panel
  becomes available immediately, and the response is discarded.
- **`read_page` reads from disk**: the Rust version therefore saves before every question.
- **PDF export**: text covered by an image appears above it in the PDF because the vector layer is
  rendered over the background image.
