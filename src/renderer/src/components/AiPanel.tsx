import { useEffect, useRef, useState } from 'react'
import { useAi, type AiMessage, type AiToolRun } from '../aiStore.js'
import { useStore } from '../store.js'
import { renderMarkdown } from '../util/chatMarkdown.js'
import { PlusIcon } from './icons.js'

/**
 * Der Assistent als rechte Spalte — gleiche Mechanik wie die Notizbuch- und Seitenspalte links,
 * nur zur anderen Seite hin eingeklappt.
 */

/** Vorschläge im leeren Chat. Ein Klick setzt sie ins Eingabefeld, statt gleich loszuschicken. */
const STARTERS = [
  { icon: '❓', text: 'Worum geht es auf dieser Seite?' },
  { icon: '🔍', text: 'Wo habe ich etwas über … notiert?' },
  { icon: '✍️', text: 'Schreib unten eine kurze Zusammenfassung dieser Seite dazu.' },
  { icon: '✏️', text: 'Lies die Handschrift auf dieser Seite vor.' }
]

function ToolRow({ run }: { run: AiToolRun }): React.ReactElement {
  const [open, setOpen] = useState(false)
  const state = run.ok === undefined ? 'busy' : run.ok ? 'ok' : 'fail'

  return (
    <div className={`ai-tool${run.ok === false ? ' is-failed' : ''}`}>
      <button className="ai-tool-head" onClick={() => setOpen(!open)}>
        <span className="ai-tool-dot" data-state={state} />
        <span className="ai-tool-label">{run.label}</span>
        <span className="ai-tool-name">{run.name}</span>
        <span className="ai-tool-chevron">{open ? '▾' : '▸'}</span>
      </button>
      {open && (
        <div className="ai-tool-body">
          {run.detail && (
            <>
              <span className="ai-tool-cap">gefragt</span>
              <pre>{run.detail}</pre>
            </>
          )}
          <span className="ai-tool-cap">{run.ok === false ? 'Fehler' : 'bekommen'}</span>
          <pre>{run.result ?? (run.ok === undefined ? 'läuft …' : run.summary ?? '')}</pre>
        </div>
      )}
    </div>
  )
}

function Message({ message, onUndo }: { message: AiMessage; onUndo: () => void }): React.ReactElement {
  return (
    <div className={`ai-msg is-${message.role}`}>
      {message.parts.map((part, i) =>
        part.k === 'tool' ? (
          <ToolRow key={part.run.id} run={part.run} />
        ) : (
          <div className="ai-prose" key={i}>
            {renderMarkdown(part.text)}
          </div>
        )
      )}
      {/* Was im Vault passiert ist, steht unter der Antwort — samt Weg zurück. Das Strg+Z des
          Fensters reicht dafür nicht: es kennt nur die gerade offene Seite. */}
      {message.changes && (
        <div className={`ai-changed${message.changes.undone ? ' is-undone' : ''}`}>
          {message.changes.undone ? (
            <span>
              Zurückgenommen.
              {message.changes.notes?.length ? ` ${message.changes.notes.join('; ')}.` : ''}
            </span>
          ) : (
            <>
              <span>
                {message.changes.count} Änderung(en) an deinen Notizen.
              </span>
              <button onClick={onUndo}>zurücknehmen</button>
            </>
          )}
        </div>
      )}
    </div>
  )
}

export function AiPanel({ onCollapse }: { onCollapse: () => void }): React.ReactElement {
  const messages = useAi((s) => s.messages)
  const busy = useAi((s) => s.busy)
  const error = useAi((s) => s.error)
  const send = useAi((s) => s.send)
  const stop = useAi((s) => s.stop)
  const clear = useAi((s) => s.clear)
  const undoLast = useAi((s) => s.undoLast)
  const profiles = useAi((s) => s.profiles)
  const activeId = useAi((s) => s.activeId)
  const setActive = useAi((s) => s.setActive)
  const loadProfiles = useAi((s) => s.loadProfiles)
  const pageTitle = useStore((s) => s.page?.title)
  const open = useAi((s) => s.open)

  const [draft, setDraft] = useState('')
  const log = useRef<HTMLDivElement>(null)
  const input = useRef<HTMLTextAreaElement>(null)

  // Die Profilliste kann sich in den Einstellungen geändert haben, während das Panel zu war.
  useEffect(() => {
    void loadProfiles()
  }, [loadProfiles])

  // Aufgeklappt heisst: man will etwas fragen. Also gleich den Cursor ins Feld.
  useEffect(() => {
    if (open) input.current?.focus()
  }, [open])

  // Ans Ende scrollen, solange Text nachläuft.
  useEffect(() => {
    const el = log.current
    if (el) el.scrollTop = el.scrollHeight
  }, [messages])

  const submit = (): void => {
    if (!draft.trim() || busy) return
    void send(draft)
    setDraft('')
  }

  const active = profiles.find((p) => p.id === activeId)

  return (
    <div className="ai-panel">
      <div className="nav-header">
        <div className="nav-header-text">
          <span className="nav-kicker">Assistent</span>
          <h4 className="nav-title">{pageTitle ?? 'Notizen'}</h4>
        </div>
        <button className="pane-collapse-btn" onClick={onCollapse} title="Assistent einklappen">
          »
        </button>
      </div>

      <div className="ai-log" ref={log}>
        {!messages.length && (
          <div className="ai-empty">
            <p className="ai-empty-lead">
              Fragen zu {pageTitle ? <b>{pageTitle}</b> : 'deinen Notizen'}.
              <br />
              Der Assistent sucht im ganzen Vault, liest Seiten und sieht sich Handschrift und
              Skizzen an, wenn es nötig ist — was er dabei anfasst, steht mit im Verlauf.
            </p>
            <div className="ai-starters">
              {STARTERS.map((starter) => (
                <button
                  key={starter.text}
                  className="ai-starter"
                  onClick={() => {
                    setDraft(starter.text)
                    input.current?.focus()
                  }}
                >
                  <span aria-hidden>{starter.icon}</span>
                  {starter.text}
                </button>
              ))}
            </div>
          </div>
        )}
        {messages.map((m, i) => (
          <Message key={i} message={m} onUndo={() => void undoLast()} />
        ))}
        {busy && <div className="ai-thinking">denkt nach …</div>}
        {error && <div className="ai-error">{error}</div>}
      </div>

      <div className="ai-compose">
        <textarea
          ref={input}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            // Enter schickt ab, Shift+Enter macht eine Zeile — wie in jedem Chat.
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault()
              submit()
            }
          }}
          rows={3}
          placeholder="Frag etwas über deine Notizen …"
        />
        <div className="ai-compose-bar">
          {/* Das Modell steht hier und nicht nur in den Einstellungen: welches gerade rechnet,
              entscheidet man mitten im Gespräch — lokal für Belangloses, Cloud fürs Schwierige. */}
          <select
            className="ai-model-pick"
            value={activeId}
            onChange={(e) => void setActive(e.target.value)}
            title={active ? `${active.model} · ${active.baseUrl}` : 'Modell wählen'}
            disabled={!profiles.length}
          >
            {profiles.length === 0 && <option value="">kein Modell eingerichtet</option>}
            {profiles.map((p) => (
              <option key={p.id} value={p.id}>
                {p.label} · {p.model}
              </option>
            ))}
          </select>
          {/* Neuer Chat steht bei der Modellwahl, nicht im Kopf: beides gehört zum Stellen der
              nächsten Frage, nicht zum Lesen des Verlaufs. */}
          <button
            className="ai-newchat"
            onClick={clear}
            disabled={!messages.length}
            title="Neuer Chat — Verlauf verwerfen"
          >
            <PlusIcon size={14} />
          </button>
          {busy ? (
            <button className="ghost small" onClick={stop}>
              Stopp
            </button>
          ) : (
            <button className="primary small" onClick={submit} disabled={!draft.trim()}>
              Fragen
            </button>
          )}
        </div>
      </div>
    </div>
  )
}
