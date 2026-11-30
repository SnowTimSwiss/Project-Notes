# Security policy

## Supported versions

Only the latest release receives fixes. The app updates itself (see the README), so please make
sure you are on the newest version before reporting.

## Reporting a vulnerability

Please **do not** open a public issue. Use GitHub's private vulnerability reporting instead: go
to the repository's **Security** tab and choose **Report a vulnerability**.

Include what you found, how to reproduce it and what impact you think it has. This is a
one-person project, so please allow some time for a response.

Areas that are especially relevant:

- the assistant's file access (it must never reach outside the vault folder),
- handling of API keys (they must never reach the renderer process),
- opening untrusted content: imported `.projectnotes` files, pasted HTML, PDFs, Office files,
  links,
- the self-update mechanism.
