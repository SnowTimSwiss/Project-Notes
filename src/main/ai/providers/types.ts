/**
 * Die schmale Schnittstelle, auf die sich alle Anbieter einigen. Bewusst kein SDK: Ollama und
 * die OpenAI-kompatiblen Dienste sind zwei überschaubare HTTP-Formate, und eine Abhängigkeit,
 * die den halben Anbieter-Zoo mitbringt, wäre für zwei Endpunkte deutlich zu viel.
 */

export interface ToolSpec {
  name: string
  description: string
  /** JSON-Schema des Parameterobjekts. */
  parameters: Record<string, unknown>
}

export interface ToolCall {
  /** Vom Anbieter vergeben (OpenAI) oder von uns nachgereicht (Ollama kennt keine IDs). */
  id: string
  name: string
  args: Record<string, unknown>
  /**
   * Anbieterspezifisches Beiwerk, das beim nächsten Request unverändert zurückgehen muss —
   * bei Gemini die `thought_signature` (`extra_content`), ohne die Folgeanfragen mit 400 scheitern.
   */
  extra?: unknown
}

/**
 * Ein Bild für das Modell. `mime` wird mitgeführt, weil eingefügte Fotos direkt weitergereicht
 * werden, statt sie erst neu zu rendern — ein JPEG als „image/png" auszugeben, nehmen manche
 * Dienste übel.
 */
export interface ChatImage {
  /** Base64 ohne „data:"-Präfix. */
  data: string
  mime: string
}

export interface ChatMessage {
  role: 'system' | 'user' | 'assistant' | 'tool'
  content: string
  /** Nur für Rollen, die das Modell als Eingabe sieht. */
  images?: ChatImage[]
  /** Nur bei role:'assistant'. */
  toolCalls?: ToolCall[]
  /** Nur bei role:'tool'. */
  toolCallId?: string
  toolName?: string
}

export interface ChatRequest {
  model: string
  messages: ChatMessage[]
  tools?: ToolSpec[]
  signal?: AbortSignal
  /** Wird für jedes Stück Antworttext gerufen, damit das Panel mitschreiben kann. */
  onDelta?: (text: string) => void
}

export interface ChatResult {
  content: string
  toolCalls: ToolCall[]
}

export interface Provider {
  readonly label: string
  chat(req: ChatRequest): Promise<ChatResult>
  /** Für die Einstellungen: welche Modelle stehen bereit? Leer, wenn der Anbieter es nicht sagt. */
  listModels(): Promise<string[]>
}

export interface ProviderConfig {
  kind: 'ollama' | 'openai'
  baseUrl: string
  apiKey?: string
}

/** Fehler, deren Text direkt im Panel angezeigt werden darf. */
export class ProviderError extends Error {}

/**
 * Verbindungsfehler in eine Meldung übersetzen, mit der man etwas anfangen kann — „fetch failed"
 * hilft niemandem weiter, „läuft Ollama?" schon.
 */
export function describeFetchError(err: unknown, baseUrl: string): ProviderError {
  const msg = err instanceof Error ? err.message : String(err)
  if (/ECONNREFUSED|fetch failed|Failed to fetch/i.test(msg)) {
    return new ProviderError(
      `Keine Verbindung zu ${baseUrl}. Läuft Ollama (\`ollama serve\`), bzw. stimmt die Adresse in den Einstellungen?`
    )
  }
  if (err instanceof Error && err.name === 'AbortError') return new ProviderError('Abgebrochen.')
  return new ProviderError(msg)
}

/** Zeilenweiser Leser für NDJSON und SSE — beide Formate kommen als Textstrom herein. */
export async function* readLines(
  body: ReadableStream<Uint8Array>,
  signal?: AbortSignal
): AsyncGenerator<string> {
  const reader = body.getReader()
  const decoder = new TextDecoder()
  let buffer = ''
  try {
    for (;;) {
      const { done, value } = await reader.read()
      if (done) break
      if (signal?.aborted) break
      buffer += decoder.decode(value, { stream: true })
      let nl: number
      while ((nl = buffer.indexOf('\n')) >= 0) {
        const line = buffer.slice(0, nl).trim()
        buffer = buffer.slice(nl + 1)
        if (line) yield line
      }
    }
    const rest = buffer.trim()
    if (rest) yield rest
  } finally {
    await reader.cancel().catch(() => undefined)
  }
}
