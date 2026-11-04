import { promises as fs } from 'node:fs'
import { shell } from 'electron'

/**
 * Nextcloud-Platzhalter (virtuelle Dateien, „Suffix“-Modus unter Linux).
 *
 * Eine nicht heruntergeladene Datei `Seite.page.json` liegt als winzige `Seite.page.json.nextcloud`
 * auf der Platte. Das Nextcloud-Programm lädt sie herunter, sobald man den Platzhalter öffnet
 * (Doppelklick im Dateimanager) — genau das tun wir hier selbst, damit nichts mehr von Hand
 * angeklickt werden muss. shell.openPath läuft über xdg-open bzw. das Open-URI-Portal und
 * funktioniert deshalb auch in der Flatpak-Sandbox.
 */
export const PLACEHOLDER_SUFFIX = '.nextcloud'

/** Nach dieser Zeit wird ein hängender Download erneut angestossen. */
const RETRY_AFTER_MS = 60_000
/** So viele Downloads gleichzeitig anstossen — sonst öffnet ein grosser Notizbuch-Baum hunderte Aufrufe. */
const MAX_PARALLEL = 4

const requested = new Map<string, number>()
const queue: string[] = []
let running = 0

async function pump(): Promise<void> {
  while (running < MAX_PARALLEL && queue.length) {
    const placeholder = queue.shift()!
    running++
    shell
      .openPath(placeholder)
      .catch(() => '')
      .finally(() => {
        running--
        void pump()
      })
  }
}

/** Stösst den Download eines Platzhalters an (höchstens einmal pro Minute und Datei). */
export function hydrate(placeholder: string): void {
  const last = requested.get(placeholder)
  if (last != null && Date.now() - last < RETRY_AFTER_MS) return
  requested.set(placeholder, Date.now())
  queue.push(placeholder)
  void pump()
}

async function exists(path: string): Promise<boolean> {
  try {
    await fs.access(path)
    return true
  } catch {
    return false
  }
}

/**
 * Stellt sicher, dass `path` lokal vorliegt: ist nur der Platzhalter da, wird er geladen und auf
 * die echte Datei gewartet. Ohne Platzhalter tut es nichts und lässt den Lesefehler normal entstehen.
 */
export async function ensureLocal(path: string, timeoutMs = 30_000): Promise<void> {
  if (await exists(path)) return
  const placeholder = path + PLACEHOLDER_SUFFIX
  if (!(await exists(placeholder))) return
  hydrate(placeholder)
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    await new Promise((r) => setTimeout(r, 300))
    if (await exists(path)) return
  }
  throw new Error(`Die Datei wird noch von Nextcloud heruntergeladen: ${path}`)
}
