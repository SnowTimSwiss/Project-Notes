#!/bin/sh
# Nur beim Entfernen aufräumen, nicht beim Update (deb: $1 = remove/purge).
case "$1" in
    upgrade|failed-upgrade|abort-install|abort-upgrade|disappear) exit 0 ;;
esac
if command -v update-alternatives >/dev/null 2>&1; then
    update-alternatives --remove project-notes '/opt/Project Notes/project-notes' >/dev/null 2>&1 || true
fi
if [ -L /usr/bin/project-notes ] && [ ! -e /usr/bin/project-notes ]; then
    rm -f /usr/bin/project-notes
fi
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database /usr/share/mime >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
fi
exit 0
