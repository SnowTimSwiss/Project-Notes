import { useEffect, useMemo, useState } from 'react'
import { TAGS, setTagAt, tagDef, type TagEntry, type TagId } from '@shared/tags.js'
import { useStore } from '../store.js'

type Filter = 'open' | TagId

/** Die Reihenfolge der Filter: offene Aufgaben zuerst, dann die übrigen Tags. */
const FILTERS: { id: Filter; label: string }[] = [
  { id: 'open', label: 'Offene Aufgaben' },
  { id: 'done', label: 'Erledigt' },
  { id: 'important', label: 'Wichtig' },
  { id: 'question', label: 'Frage' },
  { id: 'idea', label: 'Idee' },
  { id: 'definition', label: 'Definition' }
]

function matches(entry: TagEntry, filter: Filter): boolean {
  return filter === 'open' ? entry.tag === 'todo' : entry.tag === filter
}

/**
 * Übersicht aller getaggten Zeilen im Vault: offene Aufgaben, Wichtiges, Fragen … — gruppiert
 * nach Seite. Ein Klick springt zur Seite. Die Liste wird beim Öffnen frisch gelesen, damit sie
 * zeigt, was auf der Platte steht (auch von anderen Geräten).
 */
export function TagsPanel(): React.ReactElement | null {
  const open = useStore((s) => s.tagsOpen)
  const setOpen = useStore((s) => s.setTagsOpen)
  const openPage = useStore((s) => s.openPage)
  const activeNotebook = useStore((s) => s.activeNotebook)

  const [entries, setEntries] = useState<TagEntry[] | null>(null)
  const [filter, setFilter] = useState<Filter>('open')
  const [onlyNotebook, setOnlyNotebook] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!open) return
    setEntries(null)
    setError(null)
    window.notes.listTags().then(setEntries, (err: unknown) => {
      setError(err instanceof Error ? err.message : String(err))
    })
  }, [open])

  useEffect(() => {
    if (!open) return
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') setOpen(false)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [open, setOpen])

  const shown = useMemo(
    () =>
      (entries ?? []).filter(
        (e) => matches(e, filter) && (!onlyNotebook || e.notebookPath === activeNotebook)
      ),
    [entries, filter, onlyNotebook, activeNotebook]
  )

  const counts = useMemo(() => {
    const scoped = (entries ?? []).filter((e) => !onlyNotebook || e.notebookPath === activeNotebook)
    return new Map(FILTERS.map((f) => [f.id, scoped.filter((e) => matches(e, f.id)).length]))
  }, [entries, onlyNotebook, activeNotebook])

  const groups = useMemo(() => {
    const byPage = new Map<string, TagEntry[]>()
    for (const e of shown) byPage.set(e.file, [...(byPage.get(e.file) ?? []), e])
    return [...byPage.values()]
  }, [shown])

  if (!open) return null

  /** Kästchen direkt hier abhaken — ohne erst zur Seite zu springen. */
  const toggle = async (entry: TagEntry): Promise<void> => {
    const tag: TagId = entry.tag === 'done' ? 'todo' : 'done'
    const state = useStore.getState()
    try {
      if (state.currentFile === entry.file && state.page) {
        // Die offene Seite über den Store, damit Strg+Z und die Anzeige stimmen.
        const el = state.page.elements.find((e) => e.id === entry.elId)
        const html = el?.kind === 'text' ? setTagAt(el.html, entry.index, tag) : null
        if (!el || el.kind !== 'text' || html == null) throw new Error('Diese Zeile gibt es nicht mehr.')
        state.commit([{ t: 'updEl', id: el.id, before: { html: el.html }, after: { html } }])
      } else if (!(await window.notes.setTag(entry.file, entry.elId, entry.index, tag))) {
        throw new Error('Diese Zeile gibt es nicht mehr.')
      }
      setEntries((list) =>
        (list ?? []).map((e) =>
          e.file === entry.file && e.elId === entry.elId && e.index === entry.index ? { ...e, tag } : e
        )
      )
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    }
  }

  const go = (file: string): void => {
    setOpen(false)
    void openPage(file)
  }

  return (
    <div className="tagspanel-backdrop" onMouseDown={() => setOpen(false)}>
      <div className="tagspanel" onMouseDown={(e) => e.stopPropagation()}>
        <div className="tagspanel-head">
          <h2>Aufgaben und Tags</h2>
          <button className="ghost small" onClick={() => setOpen(false)} title="Schliessen (Esc)">
            ✕
          </button>
        </div>

        <div className="tagspanel-filters">
          {FILTERS.map((f) => {
            const def = tagDef(f.id === 'open' ? 'todo' : f.id)
            return (
              <button
                key={f.id}
                className={`tagspanel-filter${filter === f.id ? ' is-active' : ''}`}
                onClick={() => setFilter(f.id)}
              >
                <span
                  className={`tag-chip tag-chip-${def?.id}`}
                  style={{ '--tag-color': def?.color } as React.CSSProperties}
                >
                  {def?.glyph}
                </span>
                {f.label}
                <span className="tagspanel-count">{counts.get(f.id) ?? 0}</span>
              </button>
            )
          })}
          <label className="tagspanel-scope">
            <input
              type="checkbox"
              checked={onlyNotebook}
              onChange={(e) => setOnlyNotebook(e.target.checked)}
              disabled={!activeNotebook}
            />
            nur dieses Notizbuch
          </label>
        </div>

        <div className="tagspanel-list">
          {error && <div className="tagspanel-empty">Die Tags konnten nicht gelesen werden: {error}</div>}
          {!error && entries === null && <div className="tagspanel-empty">Wird gelesen …</div>}
          {!error && entries !== null && groups.length === 0 && (
            <div className="tagspanel-empty">
              {filter === 'open'
                ? 'Keine offenen Aufgaben. Mit Strg+1 machst du eine Zeile in einem Textblock zur Aufgabe.'
                : 'Nichts mit diesem Tag gefunden.'}
            </div>
          )}
          {groups.map((rows) => (
            <div key={rows[0].file} className="tagspanel-group">
              <button className="tagspanel-page" onClick={() => go(rows[0].file)}>
                <span className="tagspanel-page-title">{rows[0].title}</span>
                <span className="tagspanel-page-trail">
                  {rows[0].notebook} / {rows[0].section}
                </span>
              </button>
              {rows.map((r, i) => {
                const def = tagDef(r.tag)
                return (
                  <button key={i} className="tagspanel-row" onClick={() => go(r.file)}>
                    <span
                      className={`tag-chip tag-chip-${r.tag}${r.tag === 'todo' || r.tag === 'done' ? ' is-toggle' : ''}`}
                      style={{ '--tag-color': def?.color } as React.CSSProperties}
                      role={r.tag === 'todo' || r.tag === 'done' ? 'checkbox' : undefined}
                      aria-checked={r.tag === 'done'}
                      title={r.tag === 'todo' ? 'Abhaken' : r.tag === 'done' ? 'Wieder öffnen' : undefined}
                      onClick={(e) => {
                        if (r.tag !== 'todo' && r.tag !== 'done') return
                        e.stopPropagation()
                        void toggle(r)
                      }}
                    >
                      {def?.glyph}
                    </span>
                    <span className="tagspanel-text">{r.text || '(leer)'}</span>
                  </button>
                )
              })}
            </div>
          ))}
        </div>
        <div className="tagspanel-hint">
          {TAGS.length} Tags · Strg+1 Aufgabe · Strg+2 Wichtig · Strg+3 Frage · Strg+4 Idee · Strg+5 Definition
        </div>
      </div>
    </div>
  )
}
