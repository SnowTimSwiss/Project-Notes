import { promises as fs } from 'node:fs'
import { basename, join } from 'node:path'
import { app } from 'electron'
import { ulid } from 'ulid'
import type { AiProfile, AiSettings } from '../shared/types.js'
import type { SpaceEntry } from './vault.js'

/**
 * Vorbelegung: ein Profil für ein lokal laufendes Ollama. Wer keinen Schlüssel und keine
 * Adresse eintippen will, kann damit sofort loslegen, sobald `ollama serve` läuft.
 *
 * Zwei Modellplätze je Profil, weil auf einem lokalen Rechner das beste Werkzeug-Modell und das
 * beste Vision-Modell selten dasselbe sind. Fehlt visionModel, wird model auch fürs Sehen genommen.
 */
export const DEFAULT_PROFILE: AiProfile = {
  id: 'local',
  label: 'Ollama hier',
  provider: 'ollama',
  baseUrl: 'http://localhost:11434',
  model: 'gemma4',
  visionModel: 'gemma4'
}

export const AI_DEFAULTS: AiSettings = { profiles: [DEFAULT_PROFILE], activeId: DEFAULT_PROFILE.id }

/** Die Form vor den Profilen: ein einziges, flach gespeichertes Modell. */
interface LegacyAi {
  provider?: 'ollama' | 'openai'
  baseUrl?: string
  apiKey?: string
  model?: string
  visionModel?: string
}

interface Settings {
  /** Speicherorte in der Reihenfolge, wie sie erscheinen. */
  spaces?: SpaceEntry[]
  /** Die Form vor den Speicherorten: ein einziger Ordner. Nur noch zum Übernehmen gelesen. */
  vaultPath?: string
  ai?: Partial<AiSettings> & LegacyAi
  /** Kurze, zufällige Kennung dieses Geräts — steht im Namen der Strich-Häppchen. */
  deviceId?: string
}

let cache: Settings | null = null

function file(): string {
  return join(app.getPath('userData'), 'settings.json')
}

export async function load(): Promise<Settings> {
  if (cache) return cache
  try {
    cache = JSON.parse(await fs.readFile(file(), 'utf8')) as Settings
  } catch {
    cache = {}
  }
  return cache
}

/**
 * Die Speicherorte. Eine Datei aus der Zeit vor den Speicherorten hat genau einen Ordner — daraus
 * wird hier ein Speicherort, der sofort gespeichert wird, damit seine Kennung stabil bleibt.
 */
export async function spaceEntries(): Promise<SpaceEntry[]> {
  const current = await load()
  if (current.spaces) return current.spaces
  if (!current.vaultPath) return []
  const migrated: SpaceEntry = {
    id: ulid(),
    name: basename(current.vaultPath),
    path: current.vaultPath
  }
  await patch({ spaces: [migrated], vaultPath: undefined })
  return [migrated]
}

/** Kennung dieses Geräts; beim ersten Aufruf erzeugt und gespeichert. */
export async function deviceTag(): Promise<string> {
  const current = await load()
  if (current.deviceId) return current.deviceId
  const id = ulid().slice(-8).toLowerCase()
  await patch({ deviceId: id })
  return id
}

export async function setSpaceEntries(spaces: SpaceEntry[]): Promise<void> {
  await patch({ spaces })
}

export async function patch(next: Partial<Settings>): Promise<void> {
  const current = await load()
  cache = { ...current, ...next }
  await fs.mkdir(app.getPath('userData'), { recursive: true })
  await fs.writeFile(file(), JSON.stringify(cache, null, 2), 'utf8')
}

/**
 * Liest die Einstellungen und bringt sie auf die Profilform. Eine Datei aus der Zeit vor den
 * Profilen enthält ein einzelnes, flach gespeichertes Modell — daraus wird hier ein Profil, ohne
 * dass der Benutzer etwas merkt oder neu eintippen muss.
 */
export async function aiSettings(): Promise<AiSettings> {
  const stored = (await load()).ai
  if (!stored) return AI_DEFAULTS

  const profiles = Array.isArray(stored.profiles) ? stored.profiles : null
  if (profiles?.length) {
    const activeId = profiles.some((p) => p.id === stored.activeId)
      ? (stored.activeId as string)
      : profiles[0].id
    return { profiles, activeId }
  }

  const legacy: LegacyAi = stored
  const migrated: AiProfile = {
    ...DEFAULT_PROFILE,
    ...(legacy.provider ? { provider: legacy.provider } : {}),
    ...(legacy.baseUrl ? { baseUrl: legacy.baseUrl } : {}),
    ...(legacy.apiKey ? { apiKey: legacy.apiKey } : {}),
    ...(legacy.model ? { model: legacy.model } : {}),
    ...(legacy.visionModel ? { visionModel: legacy.visionModel } : {})
  }
  return { profiles: [migrated], activeId: migrated.id }
}

/** Das Profil, mit dem gerade gefragt wird — inklusive Schlüssel, bleibt im Hauptprozess. */
export async function activeProfile(): Promise<AiProfile> {
  const cfg = await aiSettings()
  return cfg.profiles.find((p) => p.id === cfg.activeId) ?? cfg.profiles[0] ?? DEFAULT_PROFILE
}

export async function profileById(id?: string): Promise<AiProfile> {
  if (!id) return activeProfile()
  const cfg = await aiSettings()
  return cfg.profiles.find((p) => p.id === id) ?? activeProfile()
}

/** Schreibt Profile zurück und behält dabei Schlüssel, die der Renderer gar nicht kennt. */
export async function setAiSettings(next: AiSettings): Promise<void> {
  const current = await aiSettings()
  const profiles = next.profiles.map((incoming) => {
    const old = current.profiles.find((p) => p.id === incoming.id)
    // undefined heisst „nicht angefasst" — dann bleibt der gespeicherte Schlüssel stehen.
    const apiKey = incoming.apiKey === undefined ? old?.apiKey : incoming.apiKey || undefined
    // hasKey ist Anzeige, kein Inhalt; apiKey wird unten neu gesetzt oder fällt weg.
    const { hasKey, apiKey: sent, ...rest } = incoming
    void hasKey
    void sent
    return { ...rest, ...(apiKey ? { apiKey } : {}) }
  })
  const activeId = profiles.some((p) => p.id === next.activeId) ? next.activeId : profiles[0]?.id
  await patch({ ai: { profiles, activeId: activeId ?? DEFAULT_PROFILE.id } })
}

/** Dasselbe für den Renderer: ohne Schlüssel, nur mit dem Hinweis, dass einer hinterlegt ist. */
export async function aiSettingsForRenderer(): Promise<AiSettings> {
  const cfg = await aiSettings()
  return {
    activeId: cfg.activeId,
    profiles: cfg.profiles.map(({ apiKey, ...rest }) => ({ ...rest, hasKey: Boolean(apiKey) }))
  }
}
