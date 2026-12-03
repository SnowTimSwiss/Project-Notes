import { spawn } from 'node:child_process'
import { existsSync, readFileSync, rmSync } from 'node:fs'
import { delimiter, join } from 'node:path'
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
 *   kommt, wird erst auf Klick im Hinweis installiert; danach bietet der Hinweis den Neustart an.
 *   Installiert wird hier selbst und asynchron: electron-updater ruft pkexec und dnf/apt mit
 *   spawnSync auf, das blockiert den Hauptprozess, bis die Paketverwaltung fertig ist — das
 *   Fenster friert ein und das System meldet «reagiert nicht».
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
/** Version und Datei des geladenen Updates (deb/rpm installieren sie selbst). */
let pendingVersion = ''
let downloadedFile: string | null = null
/** SHA-512 des Pakets laut latest-linux.yml aus dem Release (hex). */
let downloadedSha512: string | null = null
let installing = false
/** Ausgabe der Paketverwaltung, für die Fehlermeldung. */
let lastOutput = ''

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
  // Schon installiert, läuft nur noch die alte Version: nicht dasselbe Update noch einmal laden.
  if (last?.kind === 'installed' || last?.kind === 'installing') return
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
    autoUpdater.on('update-available', (info) => {
      pendingVersion = info.version
    })
    autoUpdater.on('download-progress', (p) => {
      send({
        kind: 'downloading',
        version: pendingVersion,
        percent: p.percent,
        transferred: p.transferred,
        total: p.total,
        bytesPerSecond: p.bytesPerSecond
      })
    })
    autoUpdater.on('update-downloaded', (info) => {
      downloadedFile = info.downloadedFile
      const ext = kind === 'rpm' ? '.rpm' : '.deb'
      const sha = info.files.find((f) => f.url.endsWith(ext))?.sha512 ?? info.sha512
      downloadedSha512 = sha ? Buffer.from(sha, 'base64').toString('hex') : null
      send({ kind: 'ready', version: info.version, needsPassword: needsPassword() })
    })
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

/** Jetzt das geladene Update installieren: deb/rpm hier, sonst neu starten und installieren. */
export function installNow(): void {
  if (last?.kind !== 'ready') return
  if (needsPassword()) {
    // Ohne Datei (wird gerade neu geladen) gibt es nichts zu installieren.
    if (downloadedFile) void installPackage(last.version, downloadedFile)
    return
  }
  // Windows: ohne Installer-Fenster. Danach in allen Fällen die neue Version starten.
  autoUpdater.quitAndInstall(kind === 'windows', true)
}

/** Nach einem installierten deb/rpm-Update die neue Version starten. */
export function restartApp(): void {
  if (last?.kind !== 'installed') return
  app.relaunch()
  app.quit()
}

function findBin(name: string): string | null {
  const dirs = [...(process.env.PATH ?? '').split(delimiter), '/usr/bin', '/bin', '/usr/sbin', '/sbin']
  for (const dir of dirs) {
    if (dir && existsSync(join(dir, name))) return join(dir, name)
  }
  return null
}

/** Exit-Code des Installationsskripts, wenn die Prüfsumme nicht stimmt. */
const BAD_CHECKSUM = 3

/**
 * Das Skript, das als root läuft. Das geladene Paket liegt im Cache des Benutzers — jedes
 * Programm, das als dieser Benutzer läuft, könnte es zwischen Download und Installation
 * austauschen und so etwas mit Root-Rechten installieren lassen. Darum kopiert root es zuerst in
 * einen eigenen, nur für root zugänglichen Ordner, prüft dort die SHA-512 aus dem Release und
 * installiert nur diese geprüfte Kopie. Datei und Prüfsumme kommen als $1/$2, nie in den
 * Befehlstext.
 */
function installScript(): string | null {
  let install: string
  if (kind === 'rpm') {
    if (findBin('zypper')) install = 'zypper --non-interactive --no-refresh install --allow-unsigned-rpm -f "$pkg"'
    else if (findBin('dnf')) install = 'dnf install --nogpgcheck -y "$pkg"'
    else if (findBin('yum')) install = 'yum install --nogpgcheck -y "$pkg"'
    else if (findBin('rpm')) install = 'rpm -Uvh --replacepkgs --replacefiles "$pkg"'
    else return null
  } else if (kind === 'deb') {
    if (!findBin('dpkg')) return null
    // Fehlende Abhängigkeiten zieht apt nach.
    install = 'DEBIAN_FRONTEND=noninteractive dpkg -i "$pkg" || DEBIAN_FRONTEND=noninteractive apt-get install -f -y'
  } else {
    return null
  }
  return [
    'set -u',
    'dir=$(mktemp -d) || exit 1',
    'trap \'rm -rf "$dir"\' EXIT',
    `pkg="$dir/update.${kind}"`,
    'cp -- "$1" "$pkg" || exit 1',
    `echo "$2  $pkg" | sha512sum -c --status || { echo "checksum mismatch" >&2; exit ${BAD_CHECKSUM}; }`,
    install
  ].join('\n')
}

/**
 * deb/rpm im Hintergrund installieren. Der Hauptprozess wartet nicht, das Fenster bleibt
 * bedienbar und zeigt den Fortschritt: erst die Passwortabfrage, dann die Paketverwaltung.
 */
async function installPackage(version: string, file: string): Promise<void> {
  if (installing) return
  const script = installScript()
  const asRoot = process.getuid?.() === 0
  const pkexec = asRoot ? null : findBin('pkexec')
  if (!downloadedSha512 || !/^[0-9a-f]{128}$/.test(downloadedSha512)) {
    // Ohne Prüfsumme aus dem Release wird nichts mit Root-Rechten installiert.
    send({ kind: 'ready', version, needsPassword: true, error: 'Für dieses Update fehlt die Prüfsumme. Bitte lade es von der Download-Seite herunter und installiere es von Hand.' })
    return
  }
  if (!script || (!asRoot && !pkexec)) {
    // Ohne pkexec oder bekannte Paketverwaltung: der Weg von electron-updater (sudo-Varianten).
    autoUpdater.quitAndInstall(false, true)
    return
  }
  installing = true
  const cmd = ['/bin/sh', '-c', script, 'sh', file, downloadedSha512]
  const [bin, ...args] = asRoot ? cmd : [pkexec!, '--disable-internal-agent', ...cmd]
  send({ kind: 'installing', version, phase: asRoot ? 'install' : 'auth' })

  const code = await new Promise<number | null>((resolve) => {
    let tail = ''
    const child = spawn(bin, args, { stdio: ['ignore', 'pipe', 'pipe'] })
    // Sobald die Paketverwaltung etwas ausgibt, ist die Passwortabfrage vorbei.
    const onData = (chunk: Buffer): void => {
      tail = (tail + chunk.toString()).slice(-2000)
      if (last?.kind === 'installing' && last.phase === 'auth') {
        send({ kind: 'installing', version, phase: 'install' })
      }
    }
    child.stdout.on('data', onData)
    child.stderr.on('data', onData)
    child.on('error', () => resolve(null))
    child.on('close', (c) => {
      lastOutput = tail
      resolve(c)
    })
  })
  installing = false

  if (code === 0) {
    send({ kind: 'installed', version })
    return
  }
  if (code === BAD_CHECKSUM) {
    // Verändert oder beschädigt: weg damit und frisch laden, statt es nochmal anzubieten.
    rmSync(file, { force: true })
    downloadedFile = null
    send({ kind: 'ready', version, needsPassword: true, error: 'Die heruntergeladene Datei passt nicht zum Release und wurde deshalb nicht installiert. Sie wird neu heruntergeladen.' })
    autoUpdater.checkForUpdates().catch(() => undefined)
    return
  }
  // pkexec: 126 = Abfrage abgebrochen, 127 = nicht berechtigt.
  const error =
    code === 126
      ? 'Die Passwortabfrage wurde abgebrochen.'
      : code === 127
        ? 'Keine Berechtigung, das Update zu installieren.'
        : `Die Installation ist fehlgeschlagen${lastLine(lastOutput) ? `: ${lastLine(lastOutput)}` : '.'}`
  send({ kind: 'ready', version, needsPassword: true, error })
}

function lastLine(text: string): string {
  const lines = text.split('\n').map((l) => l.trim()).filter(Boolean)
  return (lines.at(-1) ?? '').slice(0, 160)
}

export function openDownload(): void {
  if (last?.kind === 'available') void shell.openExternal(last.url)
}
