import type { AiProfile } from '../../shared/types.js'
import { ollamaProvider } from './providers/ollama.js'
import { openAiCompatProvider } from './providers/openaiCompat.js'
import type { Provider } from './providers/types.js'

/**
 * Profil → Anbieter. Eigenes Modul, damit sowohl der Agenten-Loop als auch die
 * Handschrift-Erkennung davon abhängen können, ohne dass die beiden sich gegenseitig importieren.
 */
export function providerFor(cfg: AiProfile): Provider {
  return cfg.provider === 'openai'
    ? openAiCompatProvider({ kind: 'openai', baseUrl: cfg.baseUrl, apiKey: cfg.apiKey })
    : ollamaProvider({ kind: 'ollama', baseUrl: cfg.baseUrl, apiKey: cfg.apiKey })
}
