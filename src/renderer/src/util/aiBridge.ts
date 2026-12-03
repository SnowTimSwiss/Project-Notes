import type { Op } from '@shared/ops.js'
import { rasterizePage, rasterizeTiles } from '../canvas/rasterize.js'
import { editorContext } from './editorContext.js'
import { loadPdfDoc } from './pdfdoc.js'
import { useStore } from '../store.js'
import { useAi } from '../aiStore.js'

/**
 * Die Gegenrichtung der KI-Anbindung: der Hauptprozess lässt hier die zwei Dinge erledigen, die
 * nur der Renderer kann.
 *
 * 1. `raster` — eine Seite zum Bild machen. Braucht Canvas, pdf.js und den Textsatz des Browsers.
 * 2. `editOpenPage` — die *gerade offene* Seite ändern. Muss durch den Store laufen, sonst gäbe
 *    es keinen Undo-Schritt und die Anzeige zeigte weiter den alten Stand. Ist die Seite nicht
 *    offen, wird `false` gemeldet und der Hauptprozess schreibt selbst auf die Platte.
 */

function sectionPathOf(file: string): string {
  return file.split('/').slice(0, -1).join('/')
}

async function pageFor(file: string): Promise<Parameters<typeof rasterizePage>[0]> {
  const state = useStore.getState()
  // Die offene Seite aus dem Store nehmen: sie kann ungespeicherte Änderungen haben, und das
  // Modell soll sehen, was auf dem Bildschirm steht — nicht den Stand auf der Platte.
  if (state.currentFile === file && state.page) return state.page
  return (await window.notes.readPage(file)).page
}

export async function handleAiInvoke(
  kind: string,
  payload: Record<string, unknown>
): Promise<unknown> {
  switch (kind) {
    case 'raster': {
      const file = String(payload.file ?? '')
      if (!file) throw new Error('Kein Dateipfad zum Rastern übergeben.')
      const page = await pageFor(file)
      const region = Array.isArray(payload.region)
        ? (payload.region.map(Number) as [number, number, number, number])
        : undefined
      return rasterizePage(page, sectionPathOf(file), {
        region,
        inkOnly: payload.inkOnly === true,
        maxEdge: typeof payload.maxEdge === 'number' ? payload.maxEdge : undefined
      })
    }

    case 'rasterTiles': {
      const file = String(payload.file ?? '')
      if (!file) throw new Error('Kein Dateipfad zum Rastern übergeben.')
      return rasterizeTiles(await pageFor(file), sectionPathOf(file), {
        maxTiles: typeof payload.maxTiles === 'number' ? payload.maxTiles : undefined
      })
    }

    // Überschreibende Änderung zeigen und auf den Benutzer warten (siehe applyToPage).
    case 'confirmChanges':
      return useAi.getState().requestConfirm({
        file: String(payload.file ?? ''),
        title: String(payload.title ?? ''),
        items: Array.isArray(payload.items) ? payload.items.map(String) : [],
        ids: Array.isArray(payload.ids) ? payload.ids.map(String) : []
      })

    case 'editOpenPage': {
      const file = String(payload.file ?? '')
      const state = useStore.getState()
      if (!file || state.currentFile !== file || !state.page) return false

      const ops = payload.ops as Op[]
      if (!Array.isArray(ops) || !ops.length) return false

      state.commit(ops)
      // Sofort schreiben statt auf den Autosave-Timer zu warten: der Hauptprozess liest die
      // Datei im selben Lauf womöglich gleich wieder.
      await state.save()
      state.setNotice(
        payload.undo === true
          ? `Zurückgenommen: ${ops.length === 1 ? 'eine Änderung' : `${ops.length} Änderungen`} des Assistenten.`
          : `Der Assistent hat ${ops.length === 1 ? 'eine Änderung' : `${ops.length} Änderungen`} gemacht. Mit Strg+Z nimmst du sie zurück.`,
        'ai-edit'
      )
      return true
    }

    // Die Textebene einer PDF-Seite. Das kann nur pdf.js, und pdf.js läuft im Renderer — dafür
    // ist es um Größenordnungen billiger und genauer, als dieselbe Seite als Bild anzusehen.
    case 'pdfText': {
      const file = String(payload.file ?? '')
      const asset = String(payload.asset ?? '')
      const from = Number(payload.from ?? 1)
      const to = Number(payload.to ?? from)
      const doc = await loadPdfDoc(sectionPathOf(file), asset)

      const out: string[] = []
      for (let n = Math.max(1, from); n <= Math.min(to, doc.numPages); n++) {
        const content = await (await doc.getPage(n)).getTextContent()
        // pdf.js liefert Textstücke ohne Zeilen; der y-Wert der Transformation trennt sie.
        let lastY: number | null = null
        let line = ''
        const lines: string[] = []
        for (const item of content.items) {
          if (!('str' in item)) continue
          const y = Math.round(item.transform[5])
          if (lastY !== null && Math.abs(y - lastY) > 2) {
            lines.push(line.trim())
            line = ''
          }
          line += item.str + (item.hasEOL ? '\n' : '')
          lastY = y
        }
        if (line.trim()) lines.push(line.trim())
        out.push(`--- Seite ${n} von ${doc.numPages} ---\n${lines.filter(Boolean).join('\n')}`)
      }
      return out.join('\n\n')
    }

    // Im Fenster zu einer Seite springen — „zeig mir das" soll etwas bewirken, nicht nur einen
    // Pfad nennen.
    case 'openPage': {
      const file = String(payload.file ?? '')
      if (!file) return false
      await useStore.getState().openPage(file)
      return true
    }

    // Was der Benutzer in diesem Moment vor sich hat — dieselbe Auskunft, die auch jeder Frage
    // beiliegt; als Werkzeug, damit das Modell sie mitten im Lauf auffrischen kann.
    case 'context':
      return editorContext()

    // Welche Seite gerade offen ist. Der Hauptprozess braucht das, bevor er eine Seite von
    // aussen umbenennt: der Renderer hielte sonst einen Pfad, den es nicht mehr gibt.
    case 'currentFile':
      return useStore.getState().currentFile ?? null

    default:
      throw new Error(`Unbekannte Renderer-Aufgabe „${kind}".`)
  }
}
