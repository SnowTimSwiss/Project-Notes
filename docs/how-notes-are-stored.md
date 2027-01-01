# How notes are stored

Notebooks, sections and pages are plain folders and files:

```
Vault/
  Maths/                     ← notebook      (.notebook.json: order, colour)
    Calculus/                ← section       (.section.json)
      Derivatives.page.json  ← page
      Derivatives.ink.json   ← recognised handwriting (derived, safe to delete)
      .strokes/<page-id>/    ← the page's strokes, in chunks of 250 strokes, plus deletion markers
      assets/                ← images, videos, PDFs, attachments, content-addressed
      .history/<page-id>/    ← earlier versions of a page (safe to delete)
  .trash/                    ← deleted items, by timestamp
```

Since version 2 of the file format, strokes are no longer stored in the page file itself but in
small chunk files under `.strokes/`. When you pause writing, your sync client only has to upload a
few KB instead of the whole page. Every device writes new strokes into its own chunks, so two
devices don't get in each other's way. Erased strokes are also noted in a small per-device
`.deleted` file, so a late sync can't bring them back. Pages in the old format still open normally and are
converted the next time they're saved.

Pages **must** be inside a section. A file placed directly in a notebook folder won't show up in
the app. All writes are atomic, and if the same page was changed on two devices, the app creates
a conflict copy instead of overwriting anything.

While you edit, the app keeps the previous state about every ten minutes. Versions are thinned out
over time (all from the last day, then one per day, then one per week) and are left out of
exported notebooks.

A **storage location** is one such `Vault/` folder. You can add several, for example one in
Nextcloud and one on a company server (*File → Storage locations*). Notebooks from all locations
appear in one list, grouped under the name of their location. You can move pages between
locations, and you can drag whole notebooks onto another location in the left column, even from
a local folder into Nextcloud.

If a folder can't be reached right now, it's shown as *unreachable* and never silently recreated.
Removing a storage location only takes it off the list. The files stay where they are.
