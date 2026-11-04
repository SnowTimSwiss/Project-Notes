import { create } from 'zustand'
import type { AiEvent, AiProfile } from '@shared/types.js'
import { diffFingerprints, pageFingerprint } from '@shared/digest.js'
import { editorContext } from './util/editorContext.js'
import { useStore } from './store.js'

/**
 * Der Gesprächszustand des Assistenten — bewusst getrennt vom Dokument-Store: der eine hält die
 * Seite samt Undo, der andere nur den Verlauf im Panel. Der *eigentliche* Verlauf (das, was das
 * Modell sieht) lebt im Hauptprozess; hier steht nur, was angezeigt wird.
 */

export interface AiToolRun {
  id: string
  name: string
  label: string
  /** Die Argumente des Aufrufs, eine Zeile je Argument. */
  detail: string
  /** undefined = läuft noch. */
  ok?: boolean
  summary?: string
  /** Das Ergebnis, gekürzt — aufklappbar, damit man nachsehen kann, was das Modell gesehen hat. */
  result?: string
}

/**
 * Eine Antwort ist eine Abfolge: Text, dann ein Werkzeug, dann wieder Text. Genau so wird sie
 * auch angezeigt — nicht alle Werkzeuge oben gesammelt, sonst sieht man nicht mehr, was wozu
 * gehörte.
 */
export type AiPart = { k: 'text'; text: string } | { k: 'tool'; run: AiToolRun }

/** Was eine Antwort im Vault angerichtet hat — und ob es noch zurückzunehmen ist. */
export interface AiChanges {
  count: number
  undone: boolean
  notes?: string[]
}

export interface AiMessage {
  role: 'user' | 'assistant'
  parts: AiPart[]
  changes?: AiChanges
}

interface AiState {
  open: boolean
  messages: AiMessage[]
  busy: boolean
  error: string | null

  /** Eingerichtete Modelle — ohne Schlüssel, die bleiben im Hauptprozess. */
  profiles: AiProfile[]
  activeId: string

  /** Abdruck der Seite bei der letzten Frage — Grundlage für „was hat sich geändert?". */
  snapshot: Record<string, string> | null
  snapshotFile: string | null

  setOpen(open: boolean): void
  send(prompt: string): Promise<void>
  stop(): void
  clear(): void
  /** Lädt die Profilliste neu; nach dem Start und nach jeder Änderung in den Einstellungen. */
  loadProfiles(): Promise<void>
  setActive(id: string): Promise<void>
  /** Nimmt zurück, was die jüngste Antwort im Vault verändert hat. */
  undoLast(): Promise<void>
  /** Einmal beim App-Start: hängt sich an den Ereignisstrom des Hauptprozesses. */
  listen(): () => void
}

export const useAi = create<AiState>((set, get) => ({
  open: false,
  messages: [],
  busy: false,
  error: null,
  profiles: [],
  activeId: '',
  snapshot: null,
  snapshotFile: null,

  setOpen(open) {
    set({ open })
  },

  clear() {
    window.notes.aiReset()
    set({ messages: [], error: null })
  },

  stop() {
    window.notes.aiCancel()
    set({ busy: false })
  },

  async loadProfiles() {
    const cfg = await window.notes.aiGetSettings()
    set({ profiles: cfg.profiles, activeId: cfg.activeId })
  },

  async setActive(id) {
    set({ activeId: id })
    await window.notes.aiSetActive(id)
  },

  async undoLast() {
    const index = get().messages.findLastIndex((m) => m.changes && !m.changes.undone)
    if (index < 0) return

    const notes = await window.notes.aiUndo()
    const messages = [...get().messages]
    const target = messages[index]
    messages[index] = { ...target, changes: { ...target.changes!, undone: true, notes } }
    set({ messages })
    // Kein reloadPage() hier: die offene Seite ist über den Store zurückgesetzt worden, und eine
    // geschlossene braucht keine Auffrischung. Ein Reload würde nur den Undo-Stapel wegwerfen.
  },

  async send(prompt) {
    const text = prompt.trim()
    if (!text || get().busy) return

    const doc = useStore.getState()
    const context = editorContext()

    // „Und jetzt?" soll ohne weiteres Nachlesen beantwortbar sein: wir vergleichen die Seite mit
    // dem Abdruck von der letzten Frage und schicken nur die Unterschiede mit.
    const fingerprint = doc.page ? pageFingerprint(doc.page) : null
    const previous = get().snapshotFile === context.file ? get().snapshot : null
    const changes = fingerprint && previous ? diffFingerprints(previous, fingerprint) : null

    set({
      snapshot: fingerprint,
      snapshotFile: context.file,
      busy: true,
      error: null,
      messages: [
        ...get().messages,
        { role: 'user', parts: [{ k: 'text', text }] },
        // Die leere Antwort steht schon da, bevor das erste Zeichen kommt — sonst springt die
        // Liste beim ersten Delta.
        { role: 'assistant', parts: [] }
      ]
    })

    try {
      await window.notes.aiAsk(text, {
        file: context.file ?? undefined,
        title: context.title ?? undefined,
        ...(context.visible ? { view: context.visible } : {}),
        zoom: context.zoom,
        tool: context.tool,
        visibleHandles: context.visibleHandles,
        hidden: context.hidden,
        selection: context.selection,
        selectedStrokes: context.selectedStrokes,
        editing: context.editing,
        // Auch leere Listen gehen mit: „seit vorhin nichts passiert" ist eine Antwort, und der
        // Hauptprozess kann sonst nicht unterscheiden, ob nichts war oder ob es die erste Frage ist.
        ...(changes ? { changes } : {})
      })
    } catch (err) {
      set({ busy: false, error: err instanceof Error ? err.message : String(err) })
    }
  },

  listen() {
    /** Ersetzt die letzte (immer die laufende) Antwort durch eine neue Teilliste. */
    const patchLast = (change: (parts: AiPart[]) => AiPart[]): void => {
      const messages = [...get().messages]
      const last = messages.at(-1)
      if (!last || last.role !== 'assistant') return
      messages[messages.length - 1] = { ...last, parts: change(last.parts) }
      set({ messages })
    }

    return window.notes.onAiEvent((event: AiEvent) => {
      switch (event.t) {
        case 'delta':
          patchLast((parts) => {
            const last = parts.at(-1)
            // An den laufenden Absatz anhängen — oder einen neuen anfangen, wenn zuletzt ein
            // Werkzeug lief. So entsteht die Abfolge von selbst.
            if (last?.k === 'text') {
              return [...parts.slice(0, -1), { k: 'text', text: last.text + event.text }]
            }
            return [...parts, { k: 'text', text: event.text }]
          })
          return
        case 'tool':
          patchLast((parts) => [
            ...parts,
            { k: 'tool', run: { id: event.id, name: event.name, label: event.label, detail: event.detail } }
          ])
          return
        case 'toolDone':
          patchLast((parts) =>
            parts.map((part) =>
              part.k === 'tool' && part.run.id === event.id
                ? { k: 'tool', run: { ...part.run, ok: event.ok, summary: event.summary, result: event.detail } }
                : part
            )
          )
          return
        case 'changed': {
          const messages = [...get().messages]
          const last = messages.at(-1)
          if (!last || last.role !== 'assistant') return
          messages[messages.length - 1] = {
            ...last,
            changes: { count: event.count, undone: false }
          }
          set({ messages })
          return
        }
        case 'done':
          set({ busy: false })
          return
        case 'error':
          set({ busy: false, error: event.message })
          return
      }
    })
  }
}))
