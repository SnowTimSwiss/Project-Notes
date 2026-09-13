import { promises as fs } from 'node:fs'
import { join } from 'node:path'
import { app } from 'electron'

interface Settings {
  vaultPath?: string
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

export async function patch(next: Partial<Settings>): Promise<void> {
  const current = await load()
  cache = { ...current, ...next }
  await fs.mkdir(app.getPath('userData'), { recursive: true })
  await fs.writeFile(file(), JSON.stringify(cache, null, 2), 'utf8')
}
