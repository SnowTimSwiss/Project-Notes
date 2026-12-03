import {
  describeFetchError,
  readLines,
  ProviderError,
  type ChatImage,
  type ChatRequest,
  type ChatResult,
  type Provider,
  type ProviderConfig,
  type ToolCall
} from './types.js'

/**
 * /v1/chat/completions — das Format, das Groq, OpenRouter, Mistral, Cerebras und auch Ollama
 * selbst sprechen. Deckt damit die kostenlosen Kontingente ab, für die es sich auf einem
 * schwachen Laptop lohnt, nicht lokal zu rechnen.
 *
 * Unterschiede zum Ollama-Adapter, die hier Arbeit machen: die Antwort kommt als SSE statt als
 * NDJSON, Werkzeugargumente trudeln stückweise als JSON-*String* ein und müssen über den Index
 * zusammengesetzt werden, und Bilder hängen nicht an der Nachricht, sondern stecken als
 * data:-URL in einem Inhaltsteil.
 */

interface Delta {
  content?: string
  tool_calls?: {
    index?: number
    id?: string
    /** Gemini legt hier die thought_signature ab (google.thought_signature). */
    extra_content?: unknown
    function?: { name?: string; arguments?: string }
  }[]
}

function contentOf(content: string, images: ChatImage[] | undefined): unknown {
  if (!images?.length) return content
  return [
    { type: 'text', text: content },
    ...images.map((img) => ({
      type: 'image_url',
      image_url: { url: `data:${img.mime};base64,${img.data}` }
    }))
  ]
}

/**
 * Gemini verlangt zu jedem früheren Werkzeugaufruf seine thought_signature zurück. Fehlt sie
 * (Verlauf stammt von einem anderen Modell, etwa nach dem Umschalten des Profils), akzeptiert
 * der Dienst diesen dokumentierten Platzhalter.
 */
const GEMINI_SKIP_SIGNATURE = { google: { thought_signature: 'skip_thought_signature_validator' } }

export function openAiCompatProvider(config: ProviderConfig): Provider {
  const base = config.baseUrl.replace(/\/+$/, '')
  const isGemini = /generativelanguage\.googleapis\.com/i.test(base)

  const headers = (): Record<string, string> => ({
    'Content-Type': 'application/json',
    ...(config.apiKey ? { Authorization: `Bearer ${config.apiKey}` } : {})
  })

  return {
    label: 'OpenAI-kompatibel',

    async listModels() {
      try {
        const res = await fetch(`${base}/models`, { headers: headers() })
        if (!res.ok) return []
        const data = (await res.json()) as { data?: { id?: string }[] }
        return (data.data ?? []).flatMap((m) => (m.id ? [m.id] : []))
      } catch {
        return []
      }
    },

    async chat(req: ChatRequest): Promise<ChatResult> {
      const body = {
        model: req.model,
        stream: true,
        messages: req.messages.map((m) => {
          if (m.role === 'tool') {
            return { role: 'tool', tool_call_id: m.toolCallId ?? m.toolName, content: m.content }
          }
          if (m.role === 'assistant' && m.toolCalls?.length) {
            return {
              role: 'assistant',
              content: m.content || null,
              tool_calls: m.toolCalls.map((c) => ({
                id: c.id,
                type: 'function',
                function: { name: c.name, arguments: JSON.stringify(c.args) },
                ...(c.extra
                  ? { extra_content: c.extra }
                  : isGemini
                    ? { extra_content: GEMINI_SKIP_SIGNATURE }
                    : {})
              }))
            }
          }
          return { role: m.role, content: contentOf(m.content, m.images) }
        }),
        ...(req.tools?.length
          ? {
              tools: req.tools.map((t) => ({
                type: 'function',
                function: { name: t.name, description: t.description, parameters: t.parameters }
              }))
            }
          : {})
      }

      let res: Response
      try {
        res = await fetch(`${base}/chat/completions`, {
          method: 'POST',
          headers: headers(),
          body: JSON.stringify(body),
          signal: req.signal
        })
      } catch (err) {
        throw describeFetchError(err, base)
      }

      if (!res.ok) {
        const detail = await res.text().catch(() => '')
        throw new ProviderError(
          res.status === 401
            ? 'Der API-Schlüssel wurde abgelehnt. Bitte prüf ihn in den Einstellungen.'
            : res.status === 429
              ? 'Das Kontingent ist aufgebraucht (Rate-Limit). Versuch es später nochmal oder wechsle auf ein lokales Modell.'
              : `Anbieter antwortete ${res.status}: ${detail.slice(0, 300)}`
        )
      }
      if (!res.body) throw new ProviderError('Leere Antwort vom Anbieter.')

      let content = ''
      // Nach Index gesammelt: die Argumente kommen zeichenweise und über mehrere Ereignisse.
      const pending = new Map<number, { id: string; name: string; args: string; extra?: unknown }>()

      for await (const line of readLines(res.body, req.signal)) {
        if (!line.startsWith('data:')) continue
        const payload = line.slice(5).trim()
        if (payload === '[DONE]') break

        let parsed: { choices?: { delta?: Delta }[]; error?: { message?: string } }
        try {
          parsed = JSON.parse(payload)
        } catch {
          continue
        }
        if (parsed.error) throw new ProviderError(parsed.error.message ?? 'Unbekannter Fehler.')

        const delta = parsed.choices?.[0]?.delta
        if (!delta) continue

        if (delta.content) {
          content += delta.content
          req.onDelta?.(delta.content)
        }
        for (const call of delta.tool_calls ?? []) {
          const idx = call.index ?? 0
          const slot = pending.get(idx) ?? { id: '', name: '', args: '' }
          if (call.id) slot.id = call.id
          if (call.extra_content) slot.extra = call.extra_content
          if (call.function?.name) slot.name = call.function.name
          if (call.function?.arguments) slot.args += call.function.arguments
          pending.set(idx, slot)
        }
      }

      const toolCalls: ToolCall[] = [...pending.entries()]
        .sort((a, b) => a[0] - b[0])
        .flatMap(([idx, slot]) => {
          if (!slot.name) return []
          let args: Record<string, unknown> = {}
          try {
            args = slot.args ? (JSON.parse(slot.args) as Record<string, unknown>) : {}
          } catch {
            // Abgeschnittenes JSON — lieber mit leeren Argumenten aufrufen und das Modell die
            // Fehlermeldung des Tools lesen lassen, als den ganzen Lauf abzubrechen.
          }
          return [
            {
              id: slot.id || `call-${idx}`,
              name: slot.name,
              args,
              ...(slot.extra ? { extra: slot.extra } : {})
            }
          ]
        })

      return { content, toolCalls }
    }
  }
}
