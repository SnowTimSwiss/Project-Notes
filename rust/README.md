# Project Notes – Rust version

Starting with version 27, this version replaces the Electron app (`../src`). The data format,
`settings.json`, package names, and update files are unchanged, so an installed Electron version
can update directly to this one through its built-in updater. See [PARITY.md](PARITY.md) for
feature parity and [IDEAS.md](IDEAS.md) for ideas that came up during the rewrite.

## Structure

- `core/`: data model, vault, search, tags, archive, AI providers, Office files, `localStorage` reader (no UI)
- `app/`: window and pen (winit, glutin), interface (egui), GPU ink, PDF, audio, video, updater
- `packaging/`: packages for Linux, Windows, and Flatpak
- `progress/`: progress screenshots

## Build and test

On Linux, you need the development files for ALSA, xkbcommon, and Wayland
(Debian/Ubuntu: `libasound2-dev libxkbcommon-dev libwayland-dev pkg-config`).

```bash
cargo run --release
```

```bash
cargo test
```

## Packages

Packages are built by the release workflow (`.github/workflows/release.yml`). To build them
manually:

```bash
packaging/linux/build.sh target/dist
```

This also requires `dpkg-deb` and `rpmbuild`, and produces deb, rpm, and `latest-linux.yml`
packages. On Windows (with NSIS):

```powershell
pwsh packaging\windows\build.ps1 -OutDir target\dist
```

For Flatpak:
`flatpak-builder --user --install build packaging/flatpak/ch.tim.projectnotes.yml`.

## Environment variables

- `PROJECT_NOTES_USER_DATA`: use a different directory for `settings.json` (tests)
- `PROJECT_NOTES_PEN_DEVICE`: substring of the X11 pen device name, if it is not detected
- `PROJECT_NOTES_UPDATE_FEED`: use an update feed other than GitHub (tests)
- `PROJECT_NOTES_PACKAGE_TYPE`: force the package type (`deb`, `rpm`, `nsis`, `flatpak`)
- `PROJECT_NOTES_TRACE_START`: print startup step timings to stderr
- `PROJECT_NOTES_TRACE_FRAMES`: print per-frame timings for building, tessellating, drawing, and presenting
