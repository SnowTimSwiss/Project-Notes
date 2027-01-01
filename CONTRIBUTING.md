# Contributing to Project Notes

Thanks for stopping by! Project Notes is a personal project. I build it in my spare time,
mostly for my own use, and share it in case it helps someone else. Every idea and contribution
is appreciated, it just might take me a while to get to it. For bigger changes, please open an
issue first so we can agree on an approach before you put a lot of work in.

## Ways to help

- **Report bugs:** use the bug report template and include your OS, the package type (rpm,
  deb, rpm, Flatpak, Nix, Windows) and the app version.
- **Suggest features:** open a feature request and describe the problem you want solved, not
  only the solution you have in mind.
- **Translations:** the interface is available in English and German. Contributions to either
  translation, or to adding another language, are welcome. Please open an issue before starting
  a new language so we can coordinate.
- **Code and docs:** pull requests are welcome, especially for issues we've already talked
  about.

## Development setup

The app is written in Rust and lives in `rust/`. You need a current Rust toolchain; on Linux also
the development files for ALSA, xkbcommon and Wayland (Debian/Ubuntu: `libasound2-dev
libxkbcommon-dev libwayland-dev pkg-config`).

```bash
cd rust
cargo run --release   # start the app
cargo test            # must pass before you open a PR
```

Packaging (`rust/packaging/`) is usually only needed for releases; see
[rust/README.md](rust/README.md).

Where things live:

- `rust/core/`: data model, vault, search, tags, archive, assistant providers, Office formats
- `rust/app/`: window and pen input, user interface (egui), GPU ink, PDF, audio, video, updater
- `rust/packaging/`: deb, rpm, Windows installer and Flatpak; `flake.nix` in the root builds the Nix package
- `rust/PARITY.md`: feature-by-feature comparison with the Electron version
- `flatpak/`, `build/`: desktop file, metainfo, MIME types and icons used by the packages

The file format is described in [docs/how-notes-are-stored.md](docs/how-notes-are-stored.md).

## Pull requests

1. Fork the repository and create a branch from `main`.
2. Keep each pull request to one change. Unrelated refactoring makes reviewing harder.
3. Run `cargo test` and test your change in the running app.
4. If you change the vault file format (`*.page.json`, `.strokes/`, …), existing vaults must
   keep working. Old files have to be readable and should only be rewritten on save.
5. Describe *what* changed and *why*, and fill in the pull request template.

### Code style

- Rust, stable toolchain. Match the style of the surrounding code.
- Existing code comments are mostly in German. New comments may be in English or German.
- No new runtime dependencies without discussing them first; the app aims to stay small.
- No telemetry, and no network calls that aren't triggered by an explicit user action or
  setting.

### Commit messages

A short summary line in imperative mood ("Fix lasso selection on zoom"), optionally followed by
a body that explains why. English is preferred for new commits.

## AI-assisted contributions

These are fine, as long as you disclose them and review the result yourself. See
[AI_DISCLOSURE.md](AI_DISCLOSURE.md#ai-assisted-contributions).

## License of contributions

Project Notes is licensed under the [GNU GPL v3.0 or later](LICENSE). By submitting a
contribution you agree that it is licensed under the same terms and confirm that you have the
right to do so (inbound = outbound). There is no CLA.

## Conduct

Be respectful and constructive. See [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## Security issues

Please do **not** open a public issue for security problems. See [SECURITY.md](SECURITY.md).
