# Rust version vs. Electron 26.8.3 (as of 2026-12-11)

Measured in a Linux container (4 cores) under Xvfb **without a GPU**: both versions render in
software using Mesa/llvmpipe. Electron 44 from the repository (`electron-vite build`), Rust as a
release build. Both use the same test page: 8 text blocks, 400 strokes with 80 points each,
3 PDF pages, one SVG image, and one recording (`bench/mkvault.py`). Startup figures are medians
of 5 runs; all others are medians of 3.

| | Rust | Electron | |
|---|---:|---:|---|
| Window appears after launch | 35 ms¹ | 200 ms | 5–6× faster |
| Interface fully drawn | 395 ms¹ | 509 ms | ~20% faster |
| Open test page until fully rendered | 374 ms | 303 ms | about even (measurement granularity ~80 ms) |
| Memory (PSS, entire process tree) with page open | 192 MB | 396 MB | half as much |
| Processes | 1 | 6 | |
| Idle CPU | 0.1–0.2% | 0.0% | negligible for both |
| CPU time for 80 scroll-wheel steps (no GPU) | 36.5 s | 2.4 s | **Rust uses 15× more**, see below |
| deb package | 8.4 MB | 128.6 MB | 15× smaller |
| Installed (deb) | 28.7 MB | 393 MB | 14× smaller |
| AppImage | 12.0 MB | 161.7 MB | 13× smaller |
| rpm | 12.1 MB | 106.4 MB | 9× smaller |

¹ After the startup refactor (fonts and notebook data load on a separate thread while the window
and OpenGL are initialized; the clipboard is opened only when needed). Previously 53 / 403 ms in
a direct A/B comparison (median of 8), and 62 / 411 ms in the first measurement. With
`PROJECT_NOTES_TRACE_START=1`, the app prints startup step timings to stderr: the first frame
appears after ~210–250 ms, including ~60 ms for OpenGL initialization and ~60 ms for buffer
swap—both mostly due to this machine's software OpenGL (llvmpipe); a GPU removes that overhead.

Electron package sizes are from release v26.8.3. The Rust Windows installer will be available
after its first release run; the program alone is 29 MB on Linux.

## Startup, second round (2026-12-31)

Same container and test page, release builds started alternately, times from the app's own trace
(`PROJECT_NOTES_TRACE_START=1`), medians:

| | 27.4.1 | Now |
|---|---:|---:|
| Building the first frame once OpenGL is ready | 25 ms | 1–2 ms |
| First frame visible, files cached (9 runs) | 155 ms | 134 ms |
| First frame visible, disk cache emptied (5 runs) | 243 ms | 236 ms |

A second thread now loads the page and builds the first frame, including the font atlas, while the
window and OpenGL start. What remains is almost entirely the software OpenGL of this machine:
about 50 ms until it is ready and about 55 ms to draw and show the first frame. Neither a real GPU
nor Windows was measured. On Windows, two waits were removed that don't exist on Linux: a leftover
single-instance lock file (up to 500 ms) and starting `reg.exe` to read the dark mode setting.

## Startup on a real GPU (2027-01-01)

First measurement on real hardware: Radeon RX 6700 series, 12 threads, Wayland, files cached.
Release builds started alternately, 9 runs each, medians from `PROJECT_NOTES_TRACE_START=1` and
`PROJECT_NOTES_TRACE_FRAMES=1`, reopening the last page:

| | Before | After |
|---|---:|---:|
| Stress page (12,000 strokes): window visible | 186 ms | 43 ms |
| Stress page: first frame with content | 186 ms | 75 ms |
| Stress page: longest app time for one frame | ≈ 120 ms | ≈ 15 ms |
| Ordinary page (400 strokes): window visible | 54 ms | 35 ms |
| Ordinary page: first frame with content | 54 ms | 48 ms |

- **Start OpenGL while the window is being created** (Wayland). Under GNOME, the window frame
  library runs several helper programs (`dbus-send`, `gsettings`, `fc-match`) one after another.
- **Show the window in the background color first**; content follows as soon as it is ready.

- **Read ink chunks in parallel** instead of one after another.
- **Tessellate visible strokes first.** With 1,000 or more new strokes, only those within one
  screen of the view are tessellated right away; the rest follows from a background thread.
- **Upload in small portions** instead of assembling the whole page twice in memory.

The settled image matches the old version at three scroll and zoom positions, apart from the
fading scrollbars, which also differ between two runs of the same build.

## Heavy writing workload

Stress-test page from `bench/mkheavy.py`: 12,000 pressure-sensitive strokes (420,000 points,
about 28 A4 pages of handwriting, stored as the app does in 48 chunks under `.strokes/`) and
120 text blocks. With `PROJECT_NOTES_TRACE_FRAMES=1`, `bench/heavy.sh` measures the time the app
itself spends per frame (building the interface, tessellating, issuing GL commands; excluding
buffer swap):

| App time per frame (median / 95th percentile) | Before | After |
|---|---:|---:|
| Scrolling | 29.0 / 35.2 ms | 4.9 / 6.2 ms |
| Zooming | 33.3 / 49.5 ms | 4.4 / 22.1 ms |
| Writing with the mouse | 27.7 / 38.1 ms | 1.9 / 2.9 ms |
| Open page (read + tessellate + upload) | ≈ 160 + 440 + 110 ms | ≈ 60 + 120 + 80 ms |

What changed without affecting the rendered image (the old and new versions are pixel-identical
at several scroll positions):

- **Draw only visible strokes.** Previously, every frame sent the entire vertex buffer to the GPU,
  including content outside the window. The renderer now tracks each stroke's bounds and draws
  only the index ranges visible on screen, in the same order.
- **Read ink chunks directly** instead of going through `serde_json::Value` (about three times
  faster). If a stroke is corrupt, the app still tolerates the chunk and skips only that stroke.
- **Tessellate strokes across all cores when opening a page**, with one tessellator per thread.
  The cache now identifies unchanged strokes by the same `Arc`, without hashing every point again.

For comparison, Electron on the same page (CPU seconds, entire process tree, no GPU): opening
0.9 / 0.6 s, scrolling 35.9 / 2.1 s, writing 11.4 / 3.9 s, memory 497 / 627 MB. This matches the
section below: nearly all of the total is software OpenGL rendering the whole window every frame
(the Rust version now also draws more frames per second because each one is cheaper). With a GPU,
even an integrated one, app time remains at 2–5 ms per frame.

## Without a GPU, second round (2027-01-01)

CPU seconds (all threads) during 3.5 s of scripted input on the 400-stroke page, llvmpipe on a
12-thread machine, 1440×920 window, at most 60 frames per second:

| | Before | After |
|---|---:|---:|
| Scrolling | 26.4 | 5.9 |
| Writing with the pen | 27.5 | 4.2 |
| Moving the mouse over the sidebar | 27.9 | 3.5 |

- **llvmpipe uses at most 4 threads.** With 12, they mostly waited for each other: three times the
  CPU time without finishing a frame sooner. An existing `LP_NUM_THREADS` is respected.
- **Redraw only the changed rectangle**, and skip frames that equal the previous one
  (`shell/software.rs`). 347 partial frames were compared with full redraws: all identical.
- **Adaptive frame rate:** after each frame, the app pauses for as long as the frame took, so
  scrolling runs at about 20 instead of 50 frames per second on this machine.

With a GPU, none of this is active. Windows and X11 were not measured; where the system doesn't
report the buffer age, changed frames are redrawn in full. The section below describes the state
before these changes.

## Scrolling without a GPU

Without a graphics card, the Rust version uses significantly more CPU while scrolling and zooming.
95% of the time is spent in Mesa's llvmpipe threads (the software GPU), not in the app itself
(which takes 0.8 s). An almost empty page costs just as much, and disabling multisampling makes no
difference. The cause is full-frame redraw: egui redraws the entire window on every frame and
renders continuously while scrolling, whereas Chromium redraws only changed tiles.

With a real GPU, this is negligible. Without one—in virtual machines, over Remote Desktop, or with
Windows' “Microsoft Basic Render Driver”—the Rust version has noticeably higher load. Possible
mitigations: redraw only changed regions or limit the frame rate during software rendering.

Not measured because this container cannot test them: a real GPU, Windows, and pen latency.

## Measure it yourself

```bash
export BENCH_DIR=/tmp/pn-bench; mkdir -p $BENCH_DIR
node rust/progress/bench/mkpdf.js $BENCH_DIR/script.pdf     # requires Playwright
python3 rust/progress/bench/mkvault.py
Xvfb :99 -screen 0 1400x900x24 &
rust/progress/bench/start.sh rust      # ms to window, ms to interface
rust/progress/bench/run.sh rust        # window, open page, PSS MB, idle CPU %, processes
rust/progress/bench/scroll.sh rust     # CPU seconds for 80 scroll-wheel steps
rust/progress/bench/heavy.sh           # stress page: app time per frame and phase (creates it)
```

For Electron, run the same commands with `electron` (first run `npm ci && npx electron-vite build`).
The screenshots `13-bench-rust.png` and `13-bench-electron.png` show the test page in both versions.
