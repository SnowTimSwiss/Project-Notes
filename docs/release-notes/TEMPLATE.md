<!--
Release notes template for Project Notes.

How to use:
1. Copy this file to docs/release-notes/vX.Y.Z.md and fill it in.
2. Delete sections that are empty, and these comments.
3. Paste everything below the line into the GitHub release description.

Tips:
- Write for users, not developers: what can I do now, what works better, what was broken?
- One bullet per change, starting with the thing that changed ("Search finds …", "Tables …").
- Put anything that needs action from the user (file format change, manual update) under
  "Before you update".
-->
---

<!-- One or two sentences: what is this release about? -->

## Highlights

- **Feature name:** what it does and why it's useful.

## New

-

## Improved

-

## Fixed

-

## Before you update

<!-- File format changes, settings that are reset, manual steps. Delete if nothing. -->

-

## Known issues

-

## Downloads

| System | File |
|---|---|
| Windows | `Project-Notes-Setup-X.Y.Z.exe` |
| Debian, Ubuntu, Mint | `project-notes_X.Y.Z_amd64.deb` |
| Fedora, openSUSE | `project-notes-X.Y.Z.x86_64.rpm` |
| Flatpak | `*.flatpak` bundle |
| Nix, NixOS | `nix run github:SnowTimSwiss/Project-Notes/vX.Y.Z` |

Already installed? The app updates itself (Windows, deb, rpm) or tells you about the
new version (Flatpak). On Nix, update the flake input.

**Full changelog:** https://github.com/SnowTimSwiss/Project-Notes/compare/vPREVIOUS...vX.Y.Z
