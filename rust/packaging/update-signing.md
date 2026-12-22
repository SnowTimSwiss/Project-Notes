# Enable signed updates

Without a signature, the app only checks the SHA-512 hashes in `latest.yml` / `latest-linux.yml`.
Those files are in the same release as the packages: anyone who can replace release files can also
change the hashes. With signing enabled, the app accepts an update only when its feed file is
signed with your private key, which is stored only as a GitHub secret.

Run once on your machine (OpenSSL 3):

```bash
openssl genpkey -algorithm ed25519 -out update-signing.pem
```

```bash
openssl pkey -in update-signing.pem -pubout -outform DER | tail -c 32 | base64
```

1. Add the contents of `update-signing.pem` as the `UPDATE_SIGNING_KEY` repository secret
   (Settings → Secrets and variables → Actions → New repository secret).
2. Add the Base64 line from the second command as the only non-comment line in
   `rust/app/update-key.pub`, then commit it.
3. Store `update-signing.pem` safely (for example, in a password manager) and remove it from your
   computer.

Starting with the next release, the “Sign update feeds” job will sign both feeds
(`latest.yml.sig`, `latest-linux.yml.sig`).

Important:

- Create the secret before committing the public key. A version with the key accepts only signed
  updates. If the signature is missing, it shows only a notice with a download link.
- If `latest.yml` is uploaded again later (for example, by rerunning only the Windows job), rerun
  the release workflow with `only` = `sign` and the tag so the signature matches again.
- Older versions without the key (including the Electron version) ignore `.sig` files.
