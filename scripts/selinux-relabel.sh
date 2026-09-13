#!/bin/sh
# Das Projekt liegt auf einem externen ext4-Laufwerk, dessen Dateien SELinux als
# "unlabeled_t" sieht. Mit diesem Label darf Chromium seine Hilfsprozesse (Zygote, GPU)
# nicht starten — Electron bricht dann mit "GPU process isn't usable" ab.
# Deshalb nach jeder Installation die Electron-Binaries als ausführbar kennzeichnen.
[ -d node_modules/electron/dist ] || exit 0
command -v chcon >/dev/null 2>&1 || exit 0
chcon -R -t bin_t node_modules/electron/dist 2>/dev/null || true
