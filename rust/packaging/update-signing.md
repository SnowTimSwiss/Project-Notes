# Signierte Updates einschalten

Ohne Signatur prüft die App nur die SHA-512-Summen aus `latest.yml` / `latest-linux.yml`.
Die liegen aber im selben Release wie die Pakete: wer Dateien im Release austauschen kann,
kann auch die Summen anpassen. Mit einer Signatur lädt die App ein Update nur, wenn die
Feed-Datei mit deinem privaten Schlüssel signiert ist, und der liegt nur als GitHub-Secret vor.

Einmalig, auf deinem Rechner (OpenSSL 3):

```bash
openssl genpkey -algorithm ed25519 -out update-signing.pem
```

```bash
openssl pkey -in update-signing.pem -pubout -outform DER | tail -c 32 | base64
```

1. Den Inhalt von `update-signing.pem` als Repository-Secret `UPDATE_SIGNING_KEY` anlegen
   (Settings → Secrets and variables → Actions → New repository secret).
2. Die Base64-Zeile aus dem zweiten Befehl als einzige Nicht-Kommentar-Zeile in
   `rust/app/update-key.pub` eintragen und committen.
3. `update-signing.pem` sicher aufbewahren (Passwortmanager) und vom Rechner löschen.

Ab dem nächsten Release signiert der Job „Sign update feeds“ beide Feeds
(`latest.yml.sig`, `latest-linux.yml.sig`).

Wichtig:

- Erst das Secret anlegen, dann den Schlüssel committen. Eine Fassung mit Schlüssel nimmt nur
  noch signierte Updates an. Fehlt die Signatur, zeigt sie nur den Hinweis mit Download-Link.
- Wird `latest.yml` später neu hochgeladen (z. B. Windows-Job einzeln neu gestartet), den
  Release-Workflow mit `only` = `sign` und dem Tag noch einmal laufen lassen, damit die
  Signatur wieder passt.
- Ältere Fassungen ohne Schlüssel (auch die Electron-Fassung) ignorieren die `.sig`-Dateien.
