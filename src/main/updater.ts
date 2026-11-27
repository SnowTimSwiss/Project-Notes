import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { app, net, shell, type BrowserWindow } from 'electron'
import updaterPkg from 'electron-updater'
import { CH } from '../shared/ipc.js'
import type { UpdateStatus } from '../shared/types.js'

/**
 * Updates, so unauffällig wie möglich.
 *
 * - Windows (NSIS) und AppImage aktualisieren sich selbst: das Update wird im Hintergrund geladen
 *   und beim Beenden installiert. Die App zeigt nur einen kleinen Hinweis, dass es bereitliegt,
 *   mit der Möglichkeit, sofort neu zu starten.
 * - deb und rpm: ebenfalls im Hintergrund geladen. Installieren braucht Root-Rechte, das System
 *   fragt also nach dem Passwort (pkexec). Damit diese Abfrage nicht überraschend beim Schliessen
 *   kommt, wird erst auf Klick im Hinweis installiert und danach neu gestartet.
 *   electron-builder legt beim Bauen von deb/rpm die Datei resources/package-type an — daran
 *   erkennt electron-updater, welches Paket es holen muss.
 * - Flatpak aktualisiert die Software-Verwaltung. Dort fragt die App nur bei GitHub nach und weist
 *   auf die neue Version hin.
 *
 * Geprüft wird kurz nach dem Start und danach alle paar Stunden. Ohne Netz passiert einfach nichts.
 */

const { autoUpdater } = updaterPkg
const REPO = 'SnowTimSwiss/Project-Notes'
const FIRST_CHECK_MS = 15_000
const INTERVAL_MS = 6 * 60 * 60 * 1000

let win: BrowserWindow | null = null
let last: UpdateStatus | null = null

function send(status: UpdateStatus): void {
  last = status
  if (win && !win.isDestroyed()) win.webContents.send(CH.updateStatus, status)
}

type Install = 'windows' | 'appimage' | 'deb' | 'rpm' | 'flatpak' | 'other'

/** Wie ist diese Kopie installiert? */
function installKind(): Install {
  if (!app.isPackaged) return 'other'
  if (process.platform === 'win32') return 'windows'
  if (process.platform !== 'linux') return 'other'
  if (process.env.FLATPAK_ID) return 'flatpak'
  if (process.env.APPIMAGE) return 'appimage'
  try {
    const file = join(process.resourcesPath, 'package-type')
    const type = existsSync(file) ? readFileSync(file, 'utf8').trim() : ''
    if (type === 'deb' || type === 'rpm') return type
  } catch {
    // keine Kennung: dann eben nur der Hinweis
  }
  return 'other'
}

const kind = installKind()

/** Kann sich diese Installation selbst aktualisieren? */
function selfUpdating(): boolean {
  return kind === 'windows' || kind === 'appimage' || kind === 'deb' || kind === 'rpm'
}

/** Braucht das Installieren Root-Rechte (Passwortabfrage)? */
function needsPassword(): boolean {
  return kind === 'deb' || kind === 'rpm'
}

/** "v26.7.0" / "26.7.0" → [26, 7, 0]; neuer als die laufende Version? */
export function isNewer(tag: string, current: string): boolean {
  const parse = (v: string): number[] => v.replace(/^v/i, '').split(/[.-]/).slice(0, 3).map((n) => Number.parseInt(n, 10) || 0)
  const a = parse(tag)
  const b = parse(current)
  for (let i = 0; i < 3; i++) {
    if ((a[i] ?? 0) !== (b[i] ?? 0)) return (a[i] ?? 0) > (b[i] ?? 0)
  }
  return false
}

/** Für deb/rpm/Flatpak: neueste Veröffentlichung bei GitHub nachsehen. */
async function checkRelease(): Promise<void> {
  try {
    const res = await net.fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'project-notes-updater' }
    })
    if (!res.ok) return
    const data = (await res.json()) as { tag_name?: string; html_url?: string; draft?: boolean; prerelease?: boolean }
    if (!data.tag_name || data.draft || data.prerelease) return
    if (!isNewer(data.tag_name, app.getVersion())) return
    send({
      kind: 'available',
      version: data.tag_name.replace(/^v/i, ''),
      url: data.html_url ?? `https://github.com/${REPO}/releases/latest`,
      how: kind === 'flatpak' ? 'flatpak' : 'download'
    })
  } catch {
    // Offline oder GitHub nicht erreichbar: später wieder.
  }
}

function check(): void {
  if (selfUpdating()) {
    autoUpdater.checkForUpdates().catch(() => undefined)
  } else if (app.isPackaged) {
    void checkRelease()
  }
}

export function startUpdates(window: BrowserWindow): void {
  win = window
  if (selfUpdating()) {
    autoUpdater.autoDownload = true
    // deb/rpm: keine Passwortabfrage aus heiterem Himmel beim Schliessen — erst auf Klick.
    autoUpdater.autoInstallOnAppQuit = !needsPassword()
    autoUpdater.on('update-downloaded', (info) =>
      send({ kind: 'ready', version: info.version, needsPassword: needsPassword() })
    )
    // Klappt das Selbst-Update nicht (offline, kein pkexec, Datei fehlt im Release …), bleibt
    // wenigstens der Hinweis mit Download-Link. Ein schon geladenes Update bleibt angeboten —
    // etwa wenn nur die Passwortabfrage abgebrochen wurde.
    autoUpdater.on('error', () => {
      if (last?.kind !== 'ready') void checkRelease()
    })
  }
  // Ein Fenster, das neu lädt, soll einen schon bekannten Stand wieder sehen.
  window.webContents.on('did-finish-load', () => {
    if (last) window.webContents.send(CH.updateStatus, last)
  })
  setTimeout(check, FIRST_CHECK_MS)
  setInterval(check, INTERVAL_MS)
}

/** Jetzt neu starten und das geladene Update installieren. */
export function installNow(): void {
  if (last?.kind !== 'ready') return
  // Windows: ohne Installer-Fenster. Danach in allen Fällen die neue Version starten.
  autoUpdater.quitAndInstall(kind === 'windows', true)
}

export function openDownload(): void {
  if (last?.kind === 'available') void shell.openExternal(last.url)
}
