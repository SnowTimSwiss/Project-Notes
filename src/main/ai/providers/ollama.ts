import {
  describeFetchError,
  readLines,
  ProviderError,
  type ChatRequest,
  type ChatResult,
  type Provider,
  type ProviderConfig,
  type ToolCall
} from './types.js'

/**
 * Ollama — lokal **und** Cloud über denselben Code: es unterscheidet sich nur die Basis-URL und
 * ein optionaler Schlüssel.
 *
 *   lokal:  http://localhost:11434   ohne Schlüssel
 *   Cloud:  https://ollama.com       mit „Authorization: Bearer <key>"
 *
 * Bewusst das native /api/chat statt des OpenAI-kompatiblen /v1: Bilder gehen dort schlicht als
 * `images: [base64]` an der Nachricht mit, und Vision-Modelle laufen darüber zuverlässiger.
 */

interface OllamaToolCall {
  function?: { name?: string; arguments?: Record<string, unknown> | string }
}

interface OllamaChunk {
  message?: { content?: string; tool_calls?: OllamaToolCall[] }
  done?: boolean
  error?: string
}

function parseArgs(raw: Record<string, unknown> | string | undefined): Record<string, unknown> {
  // Ollama liefert die Argumente als Objekt; ältere Fassungen und manche Modelle als JSON-String.
  if (!raw) return {}
  if (typeof raw !== 'string') return raw
  try {
    return JSON.parse(raw) as Record<string, unknown>
  } catch {
    return {}
  }
}

export function ollamaProvider(config: ProviderConfig): Provider {
  const base = config.baseUrl.replace(/\/+$/, '')

  const headers = (): Record<string, string> => ({
    'Content-Type': 'application/json',
    ...(config.apiKey ? { Authorization: `Bearer ${config.apiKey}` } : {})
  })

  return {
    label: base.includes('ollama.com') ? 'Ollama Cloud' : 'Ollama',

    async listModels() {
      try {
        const res = await fetch(`${base}/api/tags`, { headers: headers() })
        if (!res.ok) return []
        const data = (await res.json()) as { models?: { name?: string }[] }
        return (data.models ?? []).flatMap((m) => (m.name ? [m.name] : []))
      } catch {
        return []
      }
    },

    async chat(req: ChatRequest): Promise<ChatResult> {
      const body = {
        model: req.model,
        stream: true,
        messages: req.messages.map((m) => ({
          role: m.role,
          content: m.content,
          ...(m.images?.length ? { images: m.images.map((img) => img.data) } : {}),
          ...(m.toolCalls?.length
            ? { tool_calls: m.toolCalls.map((c) => ({ function: { name: c.name, arguments: c.args } })) }
            : {}),
          // Ollama ordnet Werkzeugergebnisse über den Namen zu, nicht über eine Aufruf-ID.
          ...(m.toolName ? { tool_name: m.toolName } : {})
        })),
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
        res = await fetch(`${base}/api/chat`, {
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
          res.status === 404
            ? `Modell „${req.model}" ist nicht installiert. Führ zuerst \`ollama pull ${req.model}\` aus.`
            : `${config.apiKey ? 'Ollama Cloud' : 'Ollama'} antwortete ${res.status}: ${detail.slice(0, 300)}`
        )
      }
      if (!res.body) throw new ProviderError('Leere Antwort von Ollama.')

      let content = ''
      const toolCalls: ToolCall[] = []

      for await (const line of readLines(res.body, req.signal)) {
        let chunk: OllamaChunk
        try {
          chunk = JSON.parse(line) as OllamaChunk
        } catch {
          continue
        }
        if (chunk.error) throw new ProviderError(chunk.error)

        const delta = chunk.message?.content
        if (delta) {
          content += delta
          req.onDelta?.(delta)
        }
        for (const call of chunk.message?.tool_calls ?? []) {
          const name = call.function?.name
          if (!name) continue
          toolCalls.push({
            // Ollama vergibt keine Aufruf-IDs — wir brauchen trotzdem eine, um Ergebnis und
            // Aufruf im Panel einander zuzuordnen.
            id: `${name}-${toolCalls.length}-${Date.now()}`,
            name,
            args: parseArgs(call.function?.arguments)
          })
        }
        if (chunk.done) break
      }

      return { content, toolCalls }
    }
  }
}
