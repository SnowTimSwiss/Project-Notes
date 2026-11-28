import { readPage, readTree, writePage } from './vault.js'
import { applyOps, type Op } from '../shared/ops.js'
import type { Page } from '../shared/types.js'
import { flattenSections } from '../shared/tree.js'
import { extractTags, setTagAt, type TagEntry, type TagId } from '../shared/tags.js'

/**
 * Alle getaggten Zeilen im Vault — Grundlage der Übersicht „Aufgaben und Tags“. Liest wie die
 * Suche jede Seite (parallel, damit ein Netzwerk-Mount nicht Seite für Seite wartet) und
 * überspringt unlesbare.
 */
export async function listTags(): Promise<TagEntry[]> {
  const tree = await readTree()
  const refs = tree.notebooks.flatMap((nb) =>
    flattenSections(nb.sections).flatMap(({ section, trail }) =>
      section.pages.map((ref) => ({ ref, space: nb.spaceName, notebook: nb.path, notebookName: nb.name, trail }))
    )
  )

  const perPage = await Promise.all(
    refs.map(async ({ ref, space, notebook, notebookName, trail }): Promise<TagEntry[]> => {
      try {
        const { page } = await readPage(ref.file, { strokes: false })
        return page.elements.flatMap((el) =>
          el.kind === 'text'
            ? extractTags(el.html).map((t) => ({
                ...t,
                file: ref.file,
                elId: el.id,
                title: ref.title,
                space,
                notebook: notebookName,
                notebookPath: notebook,
                section: trail
              }))
            : []
        )
      } catch {
        return []
      }
    })
  )
  return perPage.flat()
}

/**
 * Ändert das Tag einer Zeile auf einer Seite, die gerade nicht offen ist (die offene ändert der
 * Renderer über seinen Store, damit Undo und Anzeige stimmen). Liefert die Ops für das Journal
 * oder null, wenn es die Zeile nicht mehr gibt.
 */
export function retagOps(page: Page, elId: string, index: number, tag: TagId): Op[] | null {
  const el = page.elements.find((e) => e.id === elId)
  if (!el || el.kind !== 'text') return null
  const html = setTagAt(el.html, index, tag)
  if (html == null || html === el.html) return null
  return [{ t: 'updEl', id: elId, before: { html: el.html }, after: { html } }]
}

export async function retagOnDisk(file: string, elId: string, index: number, tag: TagId): Promise<boolean> {
  const loaded = await readPage(file)
  const ops = retagOps(loaded.page, elId, index, tag)
  if (!ops) return false
  await writePage(file, applyOps(loaded.page, ops), loaded.mtimeMs)
  return true
}
