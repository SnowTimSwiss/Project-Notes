import { Fragment, useEffect, useState } from 'react'
import { useStore } from '../store.js'
import { useAi } from '../aiStore.js'
import { APP_VERSION } from '@shared/version.js'
import { flattenSections } from '@shared/tree.js'
import { InlineRename } from './InlineRename.js'
import {
  ArrowLeftIcon,
  FolderIcon,
  InfoIcon,
  NotebookIcon,
  PageIcon,
  PenIcon,
  SparkIcon
} from './icons.js'
import type { AiProbeStep, AiProfile, AiSettings } from '@shared/types.js'

type Panel = 'info' | 'vault' | 'keys' | 'ai'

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
  const spaces = useStore((s) => s.spaces)
  const addSpace = useStore((s) => s.addSpace)
  const renameSpace = useStore((s) => s.renameSpace)
  const removeSpace = useStore((s) => s.removeSpace)
  const tree = useStore((s) => s.tree)
  const currentFile = useStore((s) => s.currentFile)
  const page = useStore((s) => s.page)
  const mtimeMs = useStore((s) => s.mtimeMs)
  const dirty = useStore((s) => s.dirty)
  const save = useStore((s) => s.save)

  const [panel, setPanel] = useState<Panel>('info')
  const [renaming, setRenaming] = useState<string | null>(null)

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
          <span>Speicherorte</span>
        </button>
        <button
          className={`backstage-navitem${panel === 'ai' ? ' is-active' : ''}`}
          onClick={() => setPanel('ai')}
        >
          <SparkIcon />
          <span>Assistent</span>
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
                <span>Alle Speicherorte</span>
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

        {panel === 'ai' && <AiSettingsPanel />}

        {panel === 'vault' && (
          <>
            <h1 className="backstage-title">Speicherorte</h1>
            <div className="backstage-card">
              <div className="backstage-card-head">
                <FolderIcon size={18} />
                <span>Eingerichtete Ordner</span>
              </div>
              {spaces.length === 0 && <p className="backstage-hint">Noch kein Speicherort eingerichtet.</p>}
              {spaces.map((sp) => (
                <div key={sp.id} className="space-row">
                  <div className="space-row-main">
                    {renaming === sp.id ? (
                      <InlineRename
                        initial={sp.name}
                        onDone={(name) => {
                          setRenaming(null)
                          if (name) void renameSpace(sp.id, name)
                        }}
                      />
                    ) : (
                      <span className="space-row-name">
                        {sp.name}
                        {!sp.available && <span className="space-missing">nicht erreichbar</span>}
                      </span>
                    )}
                    <p className="backstage-path">{sp.path}</p>
                  </div>
                  <div className="space-row-actions">
                    <button className="ghost small" onClick={() => setRenaming(sp.id)}>
                      Umbenennen
                    </button>
                    <button
                      className="ghost small"
                      onClick={() => {
                        if (
                          confirm(
                            `„${sp.name}“ aus der Liste entfernen?\n\nDie Notizen bleiben im Ordner ${sp.path} liegen.`
                          )
                        ) {
                          void removeSpace(sp.id)
                        }
                      }}
                    >
                      Entfernen
                    </button>
                  </div>
                </div>
              ))}
              <button className="primary" onClick={() => void addSpace()}>
                Ordner hinzufügen …
              </button>
              <p className="backstage-hint">
                Jeder Ordner ist ein Speicherort. Die Notizbücher aller Speicherorte stehen zusammen in
                einer Liste, jeweils unter dem Namen ihres Speicherorts. Am besten nimmst du Ordner in der
                Nextcloud oder auf dem Firmenserver, dann wird alles automatisch synchronisiert.
              </p>
            </div>
          </>
        )}
      </div>
    </div>
  )
}

/** Vorlagen für ein neues Modell — spart das Abtippen von Adressen, die man nicht im Kopf hat. */
const AI_PRESETS: { id: string; label: string; hint: string; value: Omit<AiProfile, 'id'> }[] = [
  {
    id: 'local',
    label: 'Ollama auf diesem Rechner',
    hint: 'Nichts verlässt deinen Rechner. Dafür muss `ollama serve` laufen, und du brauchst genug Arbeitsspeicher.',
    value: {
      label: 'Ollama hier',
      provider: 'ollama',
      baseUrl: 'http://localhost:11434',
      model: 'gemma4',
      visionModel: 'gemma4'
    }
  },
  {
    id: 'ollama-cloud',
    label: 'Ollama Cloud',
    hint: 'Dieselben Modelle, aber sie laufen auf den Servern von Ollama. Den Schlüssel gibt es unter ollama.com/settings/keys.',
    value: { label: 'Ollama Cloud', provider: 'ollama', baseUrl: 'https://ollama.com', model: '' }
  },
  {
    id: 'groq',
    label: 'Groq',
    hint: 'Kostenlos mit Tageslimit und sehr schnell. Den Schlüssel gibt es unter console.groq.com.',
    value: {
      label: 'Groq',
      provider: 'openai',
      baseUrl: 'https://api.groq.com/openai/v1',
      model: ''
    }
  },
  {
    id: 'custom',
    label: 'Eigene Adresse',
    hint: 'Alles, was das Ollama- oder OpenAI-Format versteht, etwa LM Studio, OpenRouter oder Mistral.',
    value: { label: 'Eigenes Modell', provider: 'openai', baseUrl: '', model: '' }
  }
]

/**
 * Die eingerichteten Modelle. Bewusst als Liste statt als ein einzelner Satz Felder: der
 * übliche Fall ist, dass man eines lokal und eines in der Cloud hat und im Chat umschaltet —
 * und nicht, dass man Adresse und Modellnamen jedes Mal neu eintippt.
 */
function AiSettingsPanel(): React.ReactElement {
  const [cfg, setCfg] = useState<AiSettings | null>(null)
  const [selected, setSelected] = useState<string | null>(null)
  const [models, setModels] = useState<string[]>([])
  const [status, setStatus] = useState<string | null>(null)
  const [steps, setSteps] = useState<AiProbeStep[] | null>(null)
  const [probing, setProbing] = useState(false)
  const reloadPanel = useAi((s) => s.loadProfiles)

  useEffect(() => {
    void window.notes.aiGetSettings().then((loaded) => {
      setCfg(loaded)
      setSelected(loaded.activeId)
    })
  }, [])

  /** Schreibt sofort durch — Einstellungen mit Speichern-Knopf vergisst man. */
  const write = (next: AiSettings): void => {
    setCfg(next)
    void window.notes.aiSetSettings(next).then(() => reloadPanel())
  }

  const patchProfile = (id: string, change: Partial<AiProfile>): void => {
    if (!cfg) return
    write({ ...cfg, profiles: cfg.profiles.map((p) => (p.id === id ? { ...p, ...change } : p)) })
  }

  const add = (preset: (typeof AI_PRESETS)[number]): void => {
    if (!cfg) return
    // Zeitstempel als id: eindeutig, ohne dass dafür eine Bibliothek nötig wäre.
    const id = `${preset.id}-${Date.now().toString(36)}`
    const profile: AiProfile = { ...preset.value, id }
    write({ ...cfg, profiles: [...cfg.profiles, profile], activeId: cfg.activeId || id })
    setSelected(id)
    setStatus(null)
    setModels([])
  }

  const remove = (id: string): void => {
    if (!cfg) return
    const profiles = cfg.profiles.filter((p) => p.id !== id)
    write({
      profiles,
      activeId: cfg.activeId === id ? (profiles[0]?.id ?? '') : cfg.activeId
    })
    if (selected === id) setSelected(profiles[0]?.id ?? null)
  }

  const probe = async (id: string): Promise<void> => {
    setProbing(true)
    setSteps(null)
    try {
      setSteps(await window.notes.aiProbe(id))
    } catch (err) {
      setSteps([{ name: 'Test', ok: false, detail: err instanceof Error ? err.message : String(err) }])
    } finally {
      setProbing(false)
    }
  }

  const test = async (id: string): Promise<void> => {
    setStatus('Verbinde …')
    const list = await window.notes.aiListModels(id)
    setModels(list)
    setStatus(
      list.length
        ? `${list.length} Modelle erreichbar.`
        : 'Keine Antwort. Läuft der Dienst, und stimmen Adresse und Schlüssel?'
    )
  }

  if (!cfg) return <p className="backstage-hint">Lädt …</p>
  const current = cfg.profiles.find((p) => p.id === selected) ?? null

  return (
    <>
      <h1 className="backstage-title">Assistent</h1>

      <div className="backstage-card">
        <div className="backstage-card-head">
          <SparkIcon size={18} />
          <span>Eingerichtete Modelle</span>
        </div>

        <ul className="ai-profile-list">
          {cfg.profiles.map((profile) => (
            <li
              key={profile.id}
              className={`ai-profile${profile.id === selected ? ' is-selected' : ''}`}
            >
              <button className="ai-profile-main" onClick={() => setSelected(profile.id)}>
                <span className="ai-profile-label">{profile.label}</span>
                <span className="ai-profile-sub">
                  {profile.model || 'kein Modell'} · {profile.baseUrl || 'keine Adresse'}
                </span>
              </button>
              <button
                className={`ghost small${profile.id === cfg.activeId ? ' is-active' : ''}`}
                onClick={() => write({ ...cfg, activeId: profile.id })}
                title="Mit diesem Modell fragen"
              >
                {profile.id === cfg.activeId ? 'aktiv' : 'aktivieren'}
              </button>
              <button className="ghost small" onClick={() => remove(profile.id)} title="Entfernen">
                ×
              </button>
            </li>
          ))}
          {!cfg.profiles.length && (
            <li className="backstage-hint">Noch nichts eingerichtet. Füg unten ein Modell hinzu.</li>
          )}
        </ul>

        <div className="ai-presets">
          {AI_PRESETS.map((preset) => (
            <button key={preset.id} className="ghost" onClick={() => add(preset)} title={preset.hint}>
              + {preset.label}
            </button>
          ))}
        </div>
      </div>

      {current && (
        <div className="backstage-card">
          <div className="backstage-card-head">
            <SparkIcon size={18} />
            <span>{current.label}</span>
          </div>

          <dl className="backstage-facts">
            <dt>Name</dt>
            <dd>
              <input
                className="ai-input"
                value={current.label}
                onChange={(e) => patchProfile(current.id, { label: e.target.value })}
              />
            </dd>
            <dt>Adresse</dt>
            <dd>
              <input
                className="ai-input"
                value={current.baseUrl}
                placeholder="http://localhost:11434"
                onChange={(e) => patchProfile(current.id, { baseUrl: e.target.value })}
              />
            </dd>
            <dt>Protokoll</dt>
            <dd>
              <select
                className="select"
                value={current.provider}
                onChange={(e) =>
                  patchProfile(current.id, { provider: e.target.value as AiProfile['provider'] })
                }
              >
                <option value="ollama">Ollama (/api/chat)</option>
                <option value="openai">OpenAI-kompatibel (/v1)</option>
              </select>
            </dd>
            <dt>Schlüssel</dt>
            <dd>
              <input
                className="ai-input"
                type="password"
                value={current.apiKey ?? ''}
                placeholder={current.hasKey ? 'Gespeichert. Zum Ersetzen einfach neu eingeben.' : 'Nur für Cloud-Dienste nötig'}
                onChange={(e) => patchProfile(current.id, { apiKey: e.target.value })}
              />
            </dd>
            <dt>Zum Denken</dt>
            <dd>
              <input
                className="ai-input"
                value={current.model}
                list="ai-model-list"
                placeholder="z. B. gemma4"
                onChange={(e) => patchProfile(current.id, { model: e.target.value })}
              />
            </dd>
            <dt>Zum Sehen</dt>
            <dd>
              <input
                className="ai-input"
                value={current.visionModel ?? ''}
                list="ai-model-list"
                placeholder="Leer lassen für dasselbe Modell"
                onChange={(e) => patchProfile(current.id, { visionModel: e.target.value })}
              />
            </dd>
          </dl>
          <datalist id="ai-model-list">
            {models.map((m) => (
              <option key={m} value={m} />
            ))}
          </datalist>

          <button className="primary" onClick={() => void test(current.id)}>
            Verbindung prüfen
          </button>
          <button className="ghost" onClick={() => void probe(current.id)} disabled={probing}>
            {probing ? 'Teste …' : 'Assistent testen'}
          </button>
          {status && <p className="backstage-hint">{status}</p>}
          {steps && (
            <ul className="ai-probe">
              {steps.map((s) => (
                <li key={s.name} className={s.ok ? 'is-ok' : 'is-fail'}>
                  <span className="ai-probe-mark">{s.ok ? '✓' : '✕'}</span>
                  <b>{s.name}:</b> {s.detail}
                </li>
              ))}
            </ul>
          )}
          <p className="backstage-hint">
            Nach dem Prüfen schlagen die beiden Modellfelder die Namen vor, die der Dienst tatsächlich
            anbietet. Handschrift liest das Seh-Modell, es muss also Bilder verstehen können
            (z. B. gemma4). Das Ergebnis landet neben der Seite in einer .ink.json und wird nur neu
            berechnet, wenn sich die Striche geändert haben.
          </p>
        </div>
      )}
    </>
  )
}
