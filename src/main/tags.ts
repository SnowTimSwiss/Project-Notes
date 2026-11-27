import { readPage, readTree } from './vault.js'
import { flattenSections } from '../shared/tree.js'
import { extractTags, type TagEntry } from '../shared/tags.js'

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
