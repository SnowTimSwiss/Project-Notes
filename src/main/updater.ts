import { app, net, shell, type BrowserWindow } from 'electron'
import updaterPkg from 'electron-updater'
import { CH } from '../shared/ipc.js'
import type { UpdateStatus } from '../shared/types.js'

/**
 * Updates, so unauffällig wie möglich.
 *
 * - AppImage und Windows (NSIS) aktualisieren sich selbst: das Update wird im Hintergrund geladen
 *   und beim Beenden installiert. Die App zeigt nur einen kleinen Hinweis, dass es bereitliegt,
 *   mit der Möglichkeit, sofort neu zu starten.
 * - deb, rpm und Flatpak können das nicht (Paketverwaltung bzw. Root-Rechte). Dort fragt die App
 *   bei GitHub nach der neuesten Version und bietet den Download an.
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

/** Kann sich diese Installation selbst aktualisieren? */
function selfUpdating(): boolean {
  if (!app.isPackaged) return false
  if (process.platform === 'win32') return true
  return process.platform === 'linux' && !!process.env.APPIMAGE && !process.env.FLATPAK_ID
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
      how: process.env.FLATPAK_ID ? 'flatpak' : 'download'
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
    autoUpdater.autoInstallOnAppQuit = true
    autoUpdater.on('update-downloaded', (info) => send({ kind: 'ready', version: info.version }))
    autoUpdater.on('error', () => undefined)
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
  if (last?.kind === 'ready') autoUpdater.quitAndInstall()
}

export function openDownload(): void {
  if (last?.kind === 'available') void shell.openExternal(last.url)
}
