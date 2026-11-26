import type { Page, SectionNode, VaultTree } from '@shared/types.js'
import { flattenSections } from '@shared/tree.js'
import { rasterizePage } from '../canvas/rasterize.js'
import { useStore } from '../store.js'
import { cleanError } from './errors.js'

export type ExportScope =
  | { kind: 'page'; file: string; title: string }
  | { kind: 'section'; path: string; name: string }
  | { kind: 'notebook'; path: string; name: string }

function findSection(sections: SectionNode[], path: string): SectionNode | null {
  for (const s of sections) {
    if (s.path === path) return s
    const inner = findSection(s.sections, path)
    if (inner) return inner
  }
  return null
}

/** Alle Seitendateien eines Bereichs in Lesereihenfolge. */
function pagesOf(tree: VaultTree, scope: ExportScope): string[] {
  if (scope.kind === 'page') return [scope.file]
  if (scope.kind === 'section') {
    const roots = tree.notebooks.flatMap((nb) => nb.sections)
    const sec = findSection(roots, scope.path)
    return sec ? flattenSections([sec]).flatMap((f) => f.section.pages.map((p) => p.file)) : []
  }
  const nb = tree.notebooks.find((n) => n.path === scope.path)
  return nb ? flattenSections(nb.sections).flatMap((f) => f.section.pages.map((p) => p.file)) : []
}

async function loadPage(file: string): Promise<Page> {
  const state = useStore.getState()
  // Die offene Seite aus dem Store: sie kann ungespeicherte Änderungen enthalten.
  if (state.currentFile === file && state.page) return state.page
  return (await window.notes.readPage(file)).page
}

/** Rastert die Seiten eines Bereichs und lässt den Hauptprozess daraus ein PDF schreiben. */
export async function exportPdf(scope: ExportScope): Promise<void> {
  const { tree, setNotice } = useStore.getState()
  if (!tree) return
  const files = pagesOf(tree, scope)
  if (!files.length) {
    setNotice('Hier gibt es keine Seiten zum Exportieren.')
    return
  }

  const images: string[] = []
  try {
    for (let i = 0; i < files.length; i++) {
      setNotice(`PDF wird vorbereitet … Seite ${i + 1} von ${files.length}`)
      const page = await loadPage(files[i])
      if (!page.elements.length && !page.strokes.length) continue
      const section = files[i].split('/').slice(0, -1).join('/')
      images.push(await rasterizePage(page, section, { maxEdge: 2400 }))
      // Dem Fenster Luft lassen — das Rastern ist schwer, die Anzeige soll nicht einfrieren.
      await new Promise((r) => setTimeout(r, 0))
    }
    if (!images.length) {
      setNotice('Alle Seiten sind leer — es gibt nichts zu exportieren.')
      return
    }
    const name = scope.kind === 'page' ? scope.title : scope.name
    const saved = await window.notes.savePdf(name, images)
    setNotice(saved ? `PDF gespeichert: ${saved}` : null)
  } catch (err) {
    setNotice(`PDF-Export fehlgeschlagen: ${cleanError(err)}`)
  }
}
