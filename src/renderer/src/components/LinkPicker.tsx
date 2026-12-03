import { useEffect, useMemo, useRef, useState } from 'react'
import { useStore } from '../store.js'
import { insertHtmlAtCaret, restoreTextFocus, savedSelectionText } from '../util/richtext.js'
import { linkTargets, matchTargets, noteHref, type NoteTarget } from '../util/notelink.js'
import { normalizeUrl } from '../util/weblink.js'
import { LinkIcon, NotebookIcon, PageIcon, SectionIcon } from './icons.js'

const MAX_HITS = 9

function escapeHtml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')
}

function iconFor(kind: NoteTarget['kind']): React.ReactElement {
  if (kind === 'page') return <PageIcon size={15} />
  if (kind === 'section') return <SectionIcon size={15} />
  return <NotebookIcon size={15} />
}

/**
 * Auswahl für Verknüpfungen: öffnet sich, sobald im Text ein „@“ getippt wird (oder über
 * Strg+K). Gesucht wird über den ganzen Pfad, damit „schule/math/test1“ genauso funktioniert
 * wie ein einzelnes Wort. Eingefügt wird ein Anker, den ein Klick später wieder öffnet.
 */
export function LinkPicker(): React.ReactElement | null {
  const picker = useStore((s) => s.linkPicker)
  const setPicker = useStore((s) => s.setLinkPicker)
  const tree = useStore((s) => s.tree)
  const setNotice = useStore((s) => s.setNotice)

  const [query, setQuery] = useState('')
  const [index, setIndex] = useState(0)
  // Über Strg+K mit markiertem Text geöffnet: die Markierung wird zum Linktext (wie in Word).
  const [label, setLabel] = useState('')
  const input = useRef<HTMLInputElement>(null)

  const targets = useMemo(() => linkTargets(tree), [tree])
  const hits = useMemo(() => matchTargets(targets, query).slice(0, MAX_HITS), [targets, query])
  const url = normalizeUrl(query)
  // Eine Webadresse steht als erster Treffer ganz oben; die Seitentreffer folgen danach.
  const rows: (NoteTarget | 'url')[] = url ? ['url', ...hits] : hits

  useEffect(() => {
    setQuery('')
    setIndex(0)
    // Über „@“ geöffnet gibt es keine Markierung — dort ist die Auswahl nur die Schreibmarke.
    setLabel(picker && !picker.fromAt ? savedSelectionText() : '')
    if (picker) input.current?.focus()
  }, [picker])

  useEffect(() => {
    setIndex(0)
  }, [query])

  if (!picker) return null

  const insertUrl = (href: string): void => {
    const html = `<a href="${escapeHtml(href)}">${escapeHtml(label || query.trim())}</a>`
    if (!insertHtmlAtCaret(html, picker.fromAt)) {
      setNotice('Klick zuerst in einen Textblock, um eine Verknüpfung einzufügen.')
    }
    setPicker(null)
  }

  const insert = (target: NoteTarget): void => {
    const text = label || `@${target.name}`
    const html = `<a href="${noteHref(target.kind, target.path)}" title="${escapeHtml(target.trail)}">${escapeHtml(
      text
    )}</a>`
    // Das auslösende „@“ steht noch im Text und wird beim Einfügen verschluckt.
    if (!insertHtmlAtCaret(html, picker.fromAt)) {
      setNotice('Klick zuerst in einen Textblock, um eine Verknüpfung einzufügen.')
    }
    setPicker(null)
  }

  const onKey = (e: React.KeyboardEvent): void => {
    // Der globale Handler in App würde sonst zusätzlich das Werkzeug zurücksetzen.
    e.stopPropagation()
    if (e.key === 'Escape') {
      // Abbrechen heisst abbrechen: das getippte „@" bleibt als gewöhnliches Zeichen stehen, und
      // der Cursor kehrt dahin zurück, wo er war — weiterschreiben ohne Mausklick.
      setPicker(null)
      restoreTextFocus()
      return
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      setIndex((i) => Math.min(i + 1, rows.length - 1))
      return
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault()
      setIndex((i) => Math.max(i - 1, 0))
      return
    }
    if (e.key === 'Enter' && rows[index]) {
      e.preventDefault()
      const row = rows[index]
      if (row === 'url' && url) insertUrl(url)
      else if (row !== 'url') insert(row)
    }
  }

  return (
    <div
      className="linkpicker-backdrop"
      onMouseDown={() => {
        setPicker(null)
        restoreTextFocus()
      }}
    >
      <div className="linkpicker" onMouseDown={(e) => e.stopPropagation()}>
        <input
          ref={input}
          className="linkpicker-input"
          placeholder={
            label
              ? `„${label.length > 40 ? `${label.slice(0, 40)}…` : label}“ verknüpfen mit einer Seite oder https://…`
              : 'Seite suchen oder Webadresse einfügen, z. B. studium/analysis oder https://…'
          }
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={onKey}
        />
        <div className="linkpicker-list">
          {rows.length === 0 && <div className="linkpicker-empty">Nichts gefunden.</div>}
          {rows.map((target, i) =>
            target === 'url' ? (
              <button
                key="url"
                className={`linkpicker-hit${i === index ? ' is-active' : ''}`}
                onMouseEnter={() => setIndex(i)}
                onClick={() => url && insertUrl(url)}
              >
                <span className="linkpicker-icon">
                  <LinkIcon size={15} />
                </span>
                <span className="linkpicker-text">
                  <span className="linkpicker-name">Webadresse einfügen</span>
                  <span className="linkpicker-trail">{url}</span>
                </span>
              </button>
            ) : (
            <button
              key={`${target.kind}:${target.path}`}
              className={`linkpicker-hit${i === index ? ' is-active' : ''}`}
              onMouseEnter={() => setIndex(i)}
              onClick={() => insert(target)}
            >
              <span className="linkpicker-icon">{iconFor(target.kind)}</span>
              <span className="linkpicker-text">
                <span className="linkpicker-name">{target.name}</span>
                <span className="linkpicker-trail">{target.trail}</span>
              </span>
            </button>
            )
          )}
        </div>
        <div className="linkpicker-hint">↑↓ wählen · Enter einfügen · Esc schliessen</div>
      </div>
    </div>
  )
}
