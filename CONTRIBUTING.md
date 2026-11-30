# Contributing to Project Notes

Thanks for your interest! Project Notes is a personal project: I build it mainly for my own
use and share it in case it helps others. So reviews may take a while, and ideas that don't fit
how I use the app may be declined — that's not a judgement on the idea. Opening an issue first
is the best way to avoid wasted work. And of course, under the GPL you're always free to fork it
and make it your own.

## Ways to help

- **Report bugs** — use the bug report template and include your OS, the package type (rpm,
  deb, AppImage, Flatpak, Windows) and the app version.
- **Suggest features** — open a feature request and describe the problem you want solved, not
  just the solution.
- **Translations** — the UI is German only for now. If you want to help with English or other
  languages, please open an issue first so we can agree on how to set up i18n.
- **Code and docs** — pull requests are welcome, especially for issues discussed beforehand.

## Development setup

Requires Node 20 or newer (CI uses Node 22).

```bash
npm install
npm run dev        # development window with hot reload
npm run typecheck  # must pass before you open a PR
```

To try a production build: `npm run app`. Packaging (`npm run dist`, `npm run dist:win`) is
normally only needed for releases.

See the [README](README.md#development) for an overview of the source layout.

## Pull requests

1. Fork the repository and create a branch from `main`.
2. Keep each pull request focused on one change. Unrelated refactoring makes review harder.
3. Run `npm run typecheck` and test your change in the running app.
4. If you change the vault file format (`*.page.json`, `.strokes/`, …), existing vaults must
   keep working: old files have to be read, and only rewritten on save.
5. Describe *what* changed and *why*, and fill in the pull request template.

### Code style

- TypeScript, strict mode. Match the style of the surrounding code.
- Existing code comments are mostly in German. New comments may be in English or German.
- No new runtime dependencies without discussing them first; the app aims to stay small.
- No telemetry, and no network calls that aren't triggered by an explicit user action or
  setting.

### Commit messages

Short summary line in imperative mood ("Fix lasso selection on zoom"), optional body explaining
why. English preferred for new commits.

## AI-assisted contributions

Allowed, but must be disclosed and reviewed by you. See
[AI_DISCLOSURE.md](AI_DISCLOSURE.md#ai-assisted-contributions).

## License of contributions

Project Notes is licensed under the [GNU GPL v3.0 or later](LICENSE). By submitting a
contribution you agree that it is licensed under the same terms and confirm that you have the
right to do so (inbound = outbound). There is no CLA.

## Conduct

Be respectful and constructive. See [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## Security issues

Please do **not** open a public issue for security problems. See [SECURITY.md](SECURITY.md).
