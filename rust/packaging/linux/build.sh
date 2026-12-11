#!/bin/bash
# Baut die Linux-Pakete der Rust-Fassung im selben Aufbau wie electron-builder, damit die
# Electron-Fassung (26.x) per Update nahtlos auf diese Fassung wechselt und umgekehrt:
#
#   deb:      project-notes_<v>_amd64.deb      → /opt/Project Notes/project-notes, /usr/bin-Link
#   rpm:      project-notes-<v>.x86_64.rpm     → dito
#   AppImage: Project-Notes-<v>.AppImage
#   latest-linux.yml mit SHA-512 (base64) und Grösse, wie electron-builder sie schreibt.
#
# Paketname, Installationsort und /usr/bin-Link stimmen mit dem Electron-Paket überein; dpkg/rpm
# ersetzen es dadurch beim Update und räumen die alten Chromium-Dateien weg.
#
# Aufruf: packaging/linux/build.sh [Ausgabeordner]   (aus rust/ oder von überall)
# Benötigt: cargo, dpkg-deb, rpmbuild, appimagetool (oder APPIMAGETOOL=/pfad/zum/tool).
# Mit SKIP_BUILD=1 wird target/release/project-notes nicht neu gebaut.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
RUST="$(cd "$HERE/../.." && pwd)"
REPO="$(cd "$RUST/.." && pwd)"
OUT="$(mkdir -p "${1:-$RUST/target/dist}" && cd "${1:-$RUST/target/dist}" && pwd)"

NAME=project-notes
PRODUCT="Project Notes"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$RUST/Cargo.toml" | head -n1)"
DESC="OneNote-artige Notizapp mit freiem Canvas, Stift und PDF-Ausdrucken"
MAINTAINER="Tim <182372604+SnowTimSwiss@users.noreply.github.com>"
HOMEPAGE="https://github.com/SnowTimSwiss/Project-Notes"

if [ "${SKIP_BUILD:-}" != 1 ]; then
  (cd "$RUST" && cargo build --release --locked -p project-notes)
fi
BIN="$RUST/target/release/$NAME"
[ -x "$BIN" ] || { echo "Programm fehlt: $BIN" >&2; exit 1; }

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# ---------------------------------------------------------------- gemeinsamer Dateibaum
# $1 = Wurzel, $2 = package-type
stage_tree() {
  local root="$1" kind="$2"
  local opt="$root/opt/$PRODUCT"
  install -Dm755 "$BIN" "$opt/$NAME"
  install -Dm644 "$REPO/LICENSE" "$opt/LICENSE"
  install -Dm644 "$RUST/app/assets/fonts/Inter-LICENSE.txt" "$opt/LICENSE.Inter.txt"
  mkdir -p "$opt/resources"
  printf '%s' "$kind" > "$opt/resources/package-type"
  chmod 644 "$opt/resources/package-type"
  install -Dm644 "$HERE/project-notes.desktop" "$root/usr/share/applications/$NAME.desktop"
  install -Dm644 "$REPO/build/linux/project-notes-mime.xml" "$root/usr/share/mime/packages/$NAME.xml"
  install -Dm644 "$REPO/build/icon-128.png" "$root/usr/share/icons/hicolor/128x128/apps/$NAME.png"
  install -Dm644 "$REPO/build/icon-256.png" "$root/usr/share/icons/hicolor/256x256/apps/$NAME.png"
  install -Dm644 "$REPO/build/icon.png" "$root/usr/share/icons/hicolor/512x512/apps/$NAME.png"
  install -Dm644 "$REPO/build/icon.svg" "$root/usr/share/icons/hicolor/scalable/apps/$NAME.svg"
}

# ---------------------------------------------------------------- deb
DEB="$OUT/${NAME}_${VERSION}_amd64.deb"
D="$WORK/deb"
stage_tree "$D" deb
mkdir -p "$D/DEBIAN"
SIZE_KB="$(du -sk --exclude=DEBIAN "$D" | cut -f1)"
cat > "$D/DEBIAN/control" <<CTRL
Package: $NAME
Version: $VERSION
Section: editors
Priority: optional
Architecture: amd64
Installed-Size: $SIZE_KB
Depends: libasound2 | libasound2t64, libxkbcommon0, libxkbcommon-x11-0, libegl1 | libgl1, libc6 (>= 2.31)
Recommends: libwayland-client0, libwayland-egl1, libx11-xcb1, libxcursor1, libxi6, xdg-utils, pkexec | policykit-1
Maintainer: $MAINTAINER
Homepage: $HOMEPAGE
Description: $DESC
 Project Notes ist eine Notizapp mit freiem Canvas, Stift und PDF-Ausdrucken.
CTRL
install -m755 "$HERE/after-install.sh" "$D/DEBIAN/postinst"
install -m755 "$HERE/after-remove.sh" "$D/DEBIAN/postrm"
dpkg-deb --root-owner-group -Zxz --build "$D" "$DEB" >/dev/null
echo "deb:      $DEB"

# ---------------------------------------------------------------- rpm
RPM_TOP="$WORK/rpm"
R="$WORK/rpmroot"
stage_tree "$R" rpm
mkdir -p "$RPM_TOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
{
  echo "Name: $NAME"
  echo "Version: $VERSION"
  echo "Release: 1"
  echo "Summary: $DESC"
  echo "License: GPL-3.0-or-later"
  echo "URL: $HOMEPAGE"
  echo "BuildArch: x86_64"
  echo "AutoReqProv: no"
  echo "Requires: alsa-lib, libxkbcommon, libxkbcommon-x11, libglvnd-egl"
  echo "Recommends: xdg-utils, polkit"
  echo "%description"
  echo "Project Notes ist eine Notizapp mit freiem Canvas, Stift und PDF-Ausdrucken."
  echo "%install"
  echo "cp -a '$R/.' %{buildroot}/"
  echo "%post"
  cat "$HERE/after-install.sh"
  # Das rpm der Electron-Fassung entfernt den /usr/bin-Link in seinem %postun, das beim Update
  # nach unserem %post läuft. %posttrans kommt danach und legt ihn wieder an.
  echo "%posttrans"
  cat "$HERE/after-install.sh"
  echo "%postun"
  # rpm ruft %postun auch beim Update auf ($1 = 1); nur beim Entfernen ($1 = 0) aufräumen.
  echo 'if [ "$1" = 0 ]; then'
  sed 's/^#!.*//' "$HERE/after-remove.sh"
  echo 'fi'
  echo "%files"
  echo "\"/opt/$PRODUCT\""
  echo "/usr/share/applications/$NAME.desktop"
  echo "/usr/share/mime/packages/$NAME.xml"
  echo "/usr/share/icons/hicolor/*/apps/$NAME.*"
} > "$RPM_TOP/SPECS/$NAME.spec"
rpmbuild --quiet -bb --define "_topdir $RPM_TOP" --define "_build_id_links none" \
  --define "__strip /bin/true" --define "__os_install_post %{nil}" --define "debug_package %{nil}" "$RPM_TOP/SPECS/$NAME.spec"
RPM="$OUT/$NAME-$VERSION.x86_64.rpm"
cp "$RPM_TOP"/RPMS/x86_64/*.rpm "$RPM"
echo "rpm:      $RPM"

# ---------------------------------------------------------------- AppImage
A="$WORK/AppDir"
mkdir -p "$A/usr/bin" "$A/usr/lib"
install -m755 "$BIN" "$A/usr/bin/$NAME"
printf 'appimage' > "$A/usr/bin/package-type"
install -Dm644 "$REPO/LICENSE" "$A/usr/share/doc/$NAME/LICENSE"
sed -e "s|^Exec=.*|Exec=$NAME %U|" -e "s|^Icon=.*|Icon=$NAME|" "$HERE/project-notes.desktop" > "$A/$NAME.desktop"
install -Dm644 "$REPO/build/icon-256.png" "$A/$NAME.png"
install -Dm644 "$REPO/build/icon-256.png" "$A/usr/share/icons/hicolor/256x256/apps/$NAME.png"
install -Dm644 "$REPO/build/linux/project-notes-mime.xml" "$A/usr/share/mime/packages/$NAME.xml"
cp "$A/$NAME.png" "$A/.DirIcon"
cat > "$A/AppRun" <<'RUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/project-notes" "$@"
RUN
chmod 755 "$A/AppRun"
APPIMAGE="$OUT/Project-Notes-$VERSION.AppImage"
TOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
if [ -z "$TOOL" ]; then
  echo "appimagetool fehlt (APPIMAGETOOL=/pfad setzen)" >&2
  exit 1
fi
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream "$A" "$APPIMAGE" >/dev/null 2>&1 \
  || ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream "$A" "$APPIMAGE"
chmod 755 "$APPIMAGE"
echo "AppImage: $APPIMAGE"

# ---------------------------------------------------------------- latest-linux.yml
sha512b64() { openssl dgst -sha512 -binary "$1" | base64 -w0; }
size() { stat -c %s "$1"; }
DATE="$(date -u +%Y-%m-%dT%H:%M:%S.000Z)"
{
  echo "version: $VERSION"
  echo "files:"
  for f in "$APPIMAGE" "$DEB" "$RPM"; do
    echo "  - url: $(basename "$f")"
    echo "    sha512: $(sha512b64 "$f")"
    echo "    size: $(size "$f")"
  done
  echo "path: $(basename "$APPIMAGE")"
  echo "sha512: $(sha512b64 "$APPIMAGE")"
  echo "releaseDate: '$DATE'"
} > "$OUT/latest-linux.yml"
echo "Feed:     $OUT/latest-linux.yml"
