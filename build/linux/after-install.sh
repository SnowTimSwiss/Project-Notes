#!/bin/sh
# Registriert die Dateitypen von Project Notes (.projectnotes und die Dateien im Notizordner),
# damit sie im Dateimanager mit der App statt mit dem Texteditor aufgehen.
mkdir -p /usr/share/mime/packages
cat > /usr/share/mime/packages/project-notes.xml <<'XML'
<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-projectnotes">
    <comment>Project-Notes-Notizbuch</comment>
    <glob pattern="*.projectnotes"/>
  </mime-type>
  <mime-type type="application/x-projectnotes-data">
    <comment>Project-Notes-Datei</comment>
    <sub-class-of type="application/json"/>
    <glob pattern="*.page.json"/>
    <glob pattern="*.ink.json"/>
    <glob pattern=".section.json"/>
    <glob pattern=".notebook.json"/>
  </mime-type>
</mime-info>
XML
update-mime-database /usr/share/mime >/dev/null 2>&1 || true
update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
exit 0
