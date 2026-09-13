import { useState } from 'react'
import { useStore } from '../store.js'
import type { PdfImportMode } from '../util/insert.js'

const OPTIONS: { mode: PdfImportMode; title: string; hint: string }[] = [
  {
    mode: 'printout',
    title: 'Ausdruck einfügen',
    hint: 'Seiten als Bilder auf die Seite zeichnen — direkt beschreib- und markierbar.'
  },
  {
    mode: 'printout+link',
    title: 'Ausdruck + Datei',
    hint: 'Seiten als Bilder, zusätzlich die Originaldatei als Anlage zum Öffnen.'
  },
  {
    mode: 'link',
    title: 'Nur Dateianlage',
    hint: 'Kein Ausdruck — nur ein Anhang, den man mit der Systemanwendung öffnet.'
  }
]

/**
 * Fragt beim Einfügen eines PDFs nach, wie es auf der Seite landen soll — wie in OneNote.
 * Bilder und alles andere brauchen die Nachfrage nicht und werden weiterhin direkt eingefügt.
 */
export function ImportDialog(): React.ReactElement | null {
  const prompt = useStore((s) => s.importPrompt)
  const cancelImport = useStore((s) => s.cancelImport)
  const resolveImport = useStore((s) => s.resolveImport)
  const [busy, setBusy] = useState(false)

  if (!prompt) return null

  const pick = async (mode: PdfImportMode): Promise<void> => {
    setBusy(true)
    try {
      await resolveImport(mode)
    } finally {
      setBusy(false)
    }
  }

  const label =
    prompt.files.length === 1 ? `„${prompt.files[0].name}“` : `${prompt.files.length} Dateien`

  return (
    <div className="import-dialog-backdrop" onMouseDown={() => !busy && cancelImport()}>
      <div className="import-dialog" onMouseDown={(e) => e.stopPropagation()}>
        <h3 className="import-dialog-title">PDF einfügen</h3>
        <p className="import-dialog-hint">Wie soll {label} eingefügt werden?</p>
        <div className="import-dialog-options">
          {OPTIONS.map((opt) => (
            <button
              key={opt.mode}
              className="import-dialog-option"
              disabled={busy}
              onClick={() => void pick(opt.mode)}
            >
              <strong>{opt.title}</strong>
              <span>{opt.hint}</span>
            </button>
          ))}
        </div>
        <button className="ghost small import-dialog-cancel" disabled={busy} onClick={() => cancelImport()}>
          {busy ? 'Fügt ein …' : 'Abbrechen'}
        </button>
      </div>
    </div>
  )
}
