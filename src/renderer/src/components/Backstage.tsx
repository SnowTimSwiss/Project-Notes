import { Fragment, useEffect, useState } from 'react'
import { useStore } from '../store.js'
import { APP_VERSION } from '@shared/version.js'
import { flattenSections } from '@shared/tree.js'
import { ArrowLeftIcon, FolderIcon, InfoIcon, NotebookIcon, PageIcon, PenIcon } from './icons.js'

type Panel = 'info' | 'vault' | 'keys'

/** Tastenkürzel stehen sonst nirgends — ohne diese Liste findet sie niemand. */
const SHORTCUTS: { keys: string; what: string }[] = [
  { keys: 'V', what: 'Zeiger' },
  { keys: 'P', what: 'Stift (auch Strg+P)' },
  { keys: 'M', what: 'Marker' },
  { keys: 'E', what: 'Radierer' },
  { keys: 'L', what: 'Lasso' },
  { keys: 'F', what: 'Form aufziehen' },
  { keys: 'Esc', what: 'Zurück zum Zeiger, Auswahl aufheben' },
  { keys: '@', what: 'Im Text: Verknüpfung auf eine andere Seite' },
  { keys: 'Strg + K', what: 'Verknüpfung einfügen' },
  { keys: 'Strg + D', what: 'Auswahl duplizieren' },
  { keys: 'Strg + Shift + < / >', what: 'Schrift kleiner / grösser' },
  { keys: 'Entf', what: 'Auswahl löschen' },
  { keys: 'Strg + Z / Y', what: 'Rückgängig / Wiederholen' },
  { keys: 'Strg + S', what: 'Speichern' },
  { keys: 'Strg + F1', what: 'Menüband ein-/ausklappen' },
  { keys: 'Strg + 0', what: 'Zoom auf 100 %' },
  { keys: 'Leertaste + Ziehen', what: 'Seite verschieben' }
]

function formatTime(ms: number): string {
  return new Date(ms).toLocaleString('de-CH', {
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit'
  })
}

/**
 * Office-„Backstage“: „Datei“ öffnet keine kleine Dropdown-Blase, sondern legt sich als eigene
 * Ansicht über die App — links die Rubriken, rechts der Inhalt, oben links der Pfeil zurück.
 */
export function Backstage(): React.ReactElement {
  const close = useStore((s) => s.setBackstage)
  const vaultPath = useStore((s) => s.vaultPath)
  const chooseVault = useStore((s) => s.chooseVault)
  const tree = useStore((s) => s.tree)
  const currentFile = useStore((s) => s.currentFile)
  const page = useStore((s) => s.page)
  const mtimeMs = useStore((s) => s.mtimeMs)
  const dirty = useStore((s) => s.dirty)
  const save = useStore((s) => s.save)

  const [panel, setPanel] = useState<Panel>('info')

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') close(false)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [close])

  const notebooks = tree?.notebooks ?? []
  const allSections = notebooks.flatMap((nb) => flattenSections(nb.sections))
  const sections = allSections.length
  const pages = allSections.reduce((n, f) => n + f.section.pages.length, 0)

  return (
    <div className="backstage">
      <div className="backstage-nav">
        <button className="backstage-back" onClick={() => close(false)} title="Zurück (Esc)">
          <ArrowLeftIcon size={18} />
        </button>
        <button
          className={`backstage-navitem${panel === 'info' ? ' is-active' : ''}`}
          onClick={() => setPanel('info')}
        >
          <InfoIcon />
          <span>Informationen</span>
        </button>
        <button
          className={`backstage-navitem${panel === 'vault' ? ' is-active' : ''}`}
          onClick={() => setPanel('vault')}
        >
          <FolderIcon />
          <span>Notiz-Ordner</span>
        </button>
        <button
          className={`backstage-navitem${panel === 'keys' ? ' is-active' : ''}`}
          onClick={() => setPanel('keys')}
        >
          <PenIcon />
          <span>Tastenkürzel</span>
        </button>
        <div className="backstage-nav-spacer" />
        <div className="backstage-version">Project Notes v{APP_VERSION}</div>
        <button className="backstage-navitem" onClick={() => void save()} disabled={!dirty}>
          <span className="backstage-navitem-icon-slot" />
          <span>{dirty ? 'Jetzt speichern' : 'Gespeichert'}</span>
        </button>
      </div>

      <div className="backstage-body">
        {panel === 'info' && (
          <>
            <h1 className="backstage-title">Informationen</h1>
            {page && currentFile ? (
              <div className="backstage-card">
                <div className="backstage-card-head">
                  <PageIcon size={18} />
                  <span>{currentFile.split('/').at(-1)?.replace(/\.page\.json$/, '')}</span>
                </div>
                <dl className="backstage-facts">
                  <dt>Pfad</dt>
                  <dd>{currentFile}</dd>
                  <dt>Zuletzt gespeichert</dt>
                  <dd>{mtimeMs ? formatTime(mtimeMs) : '—'}</dd>
                  <dt>Status</dt>
                  <dd>{dirty ? 'Ungespeicherte Änderungen' : 'Alle Änderungen gespeichert'}</dd>
                  <dt>Inhalt</dt>
                  <dd>
                    {page.elements.length} Objekte · {page.strokes.length} Striche
                  </dd>
                </dl>
              </div>
            ) : (
              <p className="backstage-hint">Keine Seite geöffnet.</p>
            )}

            <div className="backstage-card">
              <div className="backstage-card-head">
                <NotebookIcon size={18} />
                <span>Dieser Notiz-Ordner</span>
              </div>
              <dl className="backstage-facts">
                <dt>Notizbücher</dt>
                <dd>{notebooks.length}</dd>
                <dt>Abschnitte</dt>
                <dd>{sections}</dd>
                <dt>Seiten</dt>
                <dd>{pages}</dd>
              </dl>
            </div>
          </>
        )}

        {panel === 'keys' && (
          <>
            <h1 className="backstage-title">Tastenkürzel</h1>
            <div className="backstage-card">
              <dl className="backstage-facts backstage-keys">
                {SHORTCUTS.map((s) => (
                  <Fragment key={s.keys}>
                    <dt>{s.keys}</dt>
                    <dd>{s.what}</dd>
                  </Fragment>
                ))}
              </dl>
            </div>
          </>
        )}

        {panel === 'vault' && (
          <>
            <h1 className="backstage-title">Notiz-Ordner</h1>
            <div className="backstage-card">
              <div className="backstage-card-head">
                <FolderIcon size={18} />
                <span>Aktueller Ordner</span>
              </div>
              <p className="backstage-path">{vaultPath ?? 'Kein Ordner gewählt'}</p>
              <button
                className="primary"
                onClick={() => {
                  close(false)
                  void chooseVault()
                }}
              >
                Anderen Ordner wählen …
              </button>
              <p className="backstage-hint">
                Am besten einen Ordner in der Nextcloud nehmen — dann synchronisiert sich alles von selbst.
                Notizbücher sind Ordner, Abschnitte Unterordner, Seiten einzelne Dateien.
              </p>
            </div>
          </>
        )}
      </div>
    </div>
  )
}
