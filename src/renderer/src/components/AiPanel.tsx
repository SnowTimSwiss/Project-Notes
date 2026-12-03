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
  { icon: '✍️', text: 'Schreib unten auf die Seite eine kurze Zusammenfassung.' },
  { icon: '✏️', text: 'Lies die Handschrift auf dieser Seite vor.' }
]

/**
 * Kurzbefehle: ein Klick statt jedes Mal einen Satz. Sie beziehen sich auf die Auswahl, wenn es
 * eine gibt, sonst auf die offene Seite.
 */
function quickActions(hasSelection: boolean, hasInk: boolean): { label: string; prompt: string }[] {
  const target = hasSelection ? 'die Auswahl' : 'diese Seite'
  return [
    { label: 'Zusammenfassen', prompt: `Fasse ${target} kurz zusammen.` },
    {
      label: 'Lernkarten',
      prompt: `Erstelle aus ${target} Lernkarten (Frage und Antwort) und schreib sie als Tabelle unten auf die Seite.`
    },
    {
      label: 'To-dos herausziehen',
      prompt: `Zieh aus ${target} alle Aufgaben heraus und schreib sie unten als Aufgabenliste mit Kästchen auf die Seite.`
    },
    { label: 'Übersetzen', prompt: `Übersetze ${target} ins Englische und schreib die Übersetzung daneben.` },
    ...(hasInk
      ? [
          {
            label: 'Handschrift → Text',
            prompt: hasSelection
              ? 'Wandle die ausgewählte Handschrift in getippten Text um und stell ihn daneben.'
              : 'Wandle die Handschrift auf dieser Seite in getippten Text um und stell ihn daneben.'
          }
        ]
      : []),
    { label: 'Offene Aufgaben', prompt: 'Welche Aufgaben sind in meinen Notizen noch offen? Gruppiere sie nach Notizbuch.' }
  ]
}

function ConfirmCard(): React.ReactElement | null {
  const pending = useAi((s) => s.pending)
  const resolve = useAi((s) => s.resolveConfirm)
  if (!pending) return null
  return (
    <div className="ai-confirm" role="alertdialog" aria-label="Änderung bestätigen">
      <div className="ai-confirm-head">Der Assistent möchte „{pending.title}" ändern:</div>
      <ul>
        {pending.items.slice(0, 12).map((item, i) => (
          <li key={i} data-kind={item[0]}>
            {item}
          </li>
        ))}
        {pending.items.length > 12 && <li>… und {pending.items.length - 12} weitere</li>}
      </ul>
      <div className="ai-confirm-bar">
        <button className="ghost small" onClick={() => resolve(false)}>
          Verwerfen
        </button>
        <button className="primary small" onClick={() => resolve(true)} autoFocus>
          Übernehmen
        </button>
      </div>
    </div>
  )
}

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
                {message.changes.count === 1 ? '1 Änderung' : `${message.changes.count} Änderungen`} an deinen Notizen.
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
  const hasSelection = useStore((s) => s.selection.length + s.selectedStrokes.length > 0)
  const hasInk = useStore((s) => (s.page?.strokes.length ?? 0) > 0)
  const open = useAi((s) => s.open)
  const quick = useAi((s) => s.quick)
  const prefill = useAi((s) => s.prefill)
  const confirmEdits = useAi((s) => s.confirmEdits)
  const setConfirmEdits = useAi((s) => s.setConfirmEdits)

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

  // Von aussen vorbelegt (Rechtsklick „Assistent fragen …"): Text setzen, Cursor ans Ende.
  useEffect(() => {
    if (!prefill) return
    setDraft(prefill.text)
    requestAnimationFrame(() => {
      const el = input.current
      if (!el) return
      el.focus()
      el.setSelectionRange(el.value.length, el.value.length)
    })
  }, [prefill])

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
              Der Assistent durchsucht den ganzen Vault, liest Seiten und schaut sich bei Bedarf
              Handschrift und Skizzen an. Was er dabei öffnet oder ändert, siehst du im Verlauf.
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
        <ConfirmCard />
        {busy && <div className="ai-thinking">denkt nach …</div>}
        {error && <div className="ai-error">{error}</div>}
      </div>

      <div className="ai-compose">
        {!busy && pageTitle && (
          <div className="ai-quick">
            {quickActions(hasSelection, hasInk).map((a) => (
              <button key={a.label} className="ai-quick-btn" onClick={() => quick(a.prompt)} title={a.prompt}>
                {a.label}
              </button>
            ))}
          </div>
        )}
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
            title="Neuer Chat (der bisherige Verlauf wird gelöscht)"
          >
            <PlusIcon size={14} />
          </button>
          <label
            className="ai-confirm-toggle"
            title="Bevor der Assistent etwas überschreibt oder löscht, zeigt er dir die Änderung und wartet auf dein OK."
          >
            <input type="checkbox" checked={confirmEdits} onChange={(e) => setConfirmEdits(e.target.checked)} />
            vorher fragen
          </label>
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
