import type { AiProbeStep, AiProfile } from '../../shared/types.js'
import { providerFor } from './provider.js'
import type { ChatMessage, ToolSpec } from './providers/types.js'

/**
 * „Assistent testen" in den Einstellungen: prüft in drei kurzen Schritten, ob ein Profil alles
 * kann, was der Assistent braucht — antworten, Werkzeuge benutzen (samt Rückgabe des Ergebnisses,
 * genau da scheiterte Gemini mit dem thought_signature-Fehler) und Bilder sehen (Handschrift).
 * So zeigt sich ein Problem beim Einrichten statt mitten in einer Frage.
 */

const STEP_TIMEOUT_MS = 60_000

/** 32×32 rot — klein genug für jeden Dienst. */
const RED_PNG =
  'iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAK0lEQVR4nO3NQQEAAATAQATRP5QwSvC7BdjldMdn9XoHAAAAAAAAAAAAhy3SgAFYpLG4gwAAAABJRU5ErkJggg=='

const PING: ToolSpec = {
  name: 'ping',
  description: 'Testwerkzeug. Gibt ein Codewort zurück. Ruf es genau einmal auf.',
  parameters: { type: 'object', properties: {} }
}

function errorText(err: unknown): string {
  const text = err instanceof Error ? err.message : String(err)
  return text.length > 300 ? `${text.slice(0, 300)}…` : text
}

async function timed<T>(run: (signal: AbortSignal) => Promise<T>): Promise<{ value: T; ms: number }> {
  const start = Date.now()
  const value = await run(AbortSignal.timeout(STEP_TIMEOUT_MS))
  return { value, ms: Date.now() - start }
}

export async function probeProfile(cfg: AiProfile): Promise<AiProbeStep[]> {
  const provider = providerFor(cfg)
  const steps: AiProbeStep[] = []

  // 1. Überhaupt eine Antwort?
  try {
    const { value, ms } = await timed((signal) =>
      provider.chat({ model: cfg.model, messages: [{ role: 'user', content: 'Antworte nur mit: OK' }], signal })
    )
    const ok = !!value.content.trim()
    steps.push({ name: 'Antwort', ok, detail: ok ? `antwortet (${(ms / 1000).toFixed(1)} s)` : 'leere Antwort' })
    if (!ok) return steps
  } catch (err) {
    steps.push({ name: 'Antwort', ok: false, detail: errorText(err) })
    return steps
  }

  // 2. Werkzeug aufrufen und mit dem Ergebnis weitermachen.
  try {
    const messages: ChatMessage[] = [
      { role: 'user', content: 'Ruf das Werkzeug ping auf und nenne mir danach das Codewort, das es zurückgibt.' }
    ]
    const first = await timed((signal) => provider.chat({ model: cfg.model, messages, tools: [PING], signal }))
    const call = first.value.toolCalls[0]
    if (!call) {
      steps.push({
        name: 'Werkzeuge',
        ok: false,
        detail: 'Das Modell ruft keine Werkzeuge auf. Ohne Werkzeuge kann der Assistent deine Notizen nicht lesen. Wähl bitte ein anderes Modell.'
      })
    } else {
      messages.push({ role: 'assistant', content: first.value.content, toolCalls: first.value.toolCalls })
      messages.push({ role: 'tool', toolCallId: call.id, toolName: call.name, content: 'Codewort: Bergamotte' })
      const second = await timed((signal) => provider.chat({ model: cfg.model, messages, tools: [PING], signal }))
      const said = second.value.content.toLowerCase().includes('bergamotte')
      steps.push({
        name: 'Werkzeuge',
        ok: true,
        detail: said ? 'ruft Werkzeuge auf und verwertet das Ergebnis' : 'ruft Werkzeuge auf (Ergebnis nur teilweise verwertet)'
      })
    }
  } catch (err) {
    steps.push({ name: 'Werkzeuge', ok: false, detail: errorText(err) })
  }

  // 3. Bilder (Seh-Modell) — für Handschrift und Skizzen.
  const visionModel = cfg.visionModel || cfg.model
  try {
    const { value } = await timed((signal) =>
      provider.chat({
        model: visionModel,
        messages: [
          {
            role: 'user',
            content: 'Welche Farbe hat dieses Bild? Antworte mit einem Wort.',
            images: [{ data: RED_PNG, mime: 'image/png' }]
          }
        ],
        signal
      })
    )
    const answer = value.content.toLowerCase()
    const ok = /rot|red|rouge|rosso/.test(answer)
    steps.push({
      name: 'Bilder',
      ok,
      detail: ok
        ? `${visionModel} versteht Bilder und kann Handschrift lesen`
        : `${visionModel} hat das Bild nicht erkannt („${value.content.trim().slice(0, 40)}"). Für Handschrift bitte ein Seh-Modell eintragen`
    })
  } catch (err) {
    steps.push({ name: 'Bilder', ok: false, detail: `${visionModel}: ${errorText(err)}` })
  }
  return steps
}
