#!/bin/sh
# Wie das after-install von electron-builder (ohne chrome-sandbox und AppArmor-Profil, die braucht
# die Rust-Fassung nicht): /usr/bin/project-notes zeigt auf das Programm unter /opt.
EXE='/opt/Project Notes/project-notes'
if command -v update-alternatives >/dev/null 2>&1; then
    if [ -L /usr/bin/project-notes ] && [ -e /usr/bin/project-notes ] && [ "$(readlink /usr/bin/project-notes)" != /etc/alternatives/project-notes ]; then
        rm -f /usr/bin/project-notes
    fi
    update-alternatives --install /usr/bin/project-notes project-notes "$EXE" 100 >/dev/null 2>&1 || ln -sf "$EXE" /usr/bin/project-notes
else
    ln -sf "$EXE" /usr/bin/project-notes
fi
# Das Electron-Paket hat ein AppArmor-Profil für Chromium hinterlegt; es gehört zu keinem Paket
# mehr und würde nur stören.
if [ -f /etc/apparmor.d/project-notes ] && grep -q chrome-sandbox /etc/apparmor.d/project-notes 2>/dev/null; then
    if command -v apparmor_parser >/dev/null 2>&1; then
        apparmor_parser --remove /etc/apparmor.d/project-notes >/dev/null 2>&1 || true
    fi
    rm -f /etc/apparmor.d/project-notes
fi
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database /usr/share/mime >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
exit 0
