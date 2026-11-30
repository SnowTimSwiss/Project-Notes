import { createReadStream } from 'node:fs'
import { stat } from 'node:fs/promises'
import { join } from 'node:path'
import { Readable } from 'node:stream'
import { pathToFileURL } from 'node:url'
import { app, BrowserWindow, dialog, net, protocol, session, shell } from 'electron'
import { installDisplayRecovery } from './display.js'
import { applySpaces, importExternalFile, isRecordingActive, registerIpc } from './ipc.js'
import { ensureLocal } from './placeholders.js'
import * as vault from './vault.js'
import { stopWatching } from './watcher.js'
import { startUpdates } from './updater.js'
import { warmSearchCache } from './search.js'

// Nativer Wayland-Betrieb: nötig, damit Chromium das Tablet-Protokoll (Stiftdruck) sieht.
app.commandLine.appendSwitch('ozone-platform-hint', 'auto')
app.commandLine.appendSwitch('enable-wayland-ime')

// Eingefügte Folien/Bilder werden über ein eigenes Schema ausgeliefert, statt sie als riesige
// Base64-Strings durch den Renderer zu schleifen.
// corsEnabled: pdf.js lädt PDFs per fetch() statt per <img src> — ohne CORS-Freigabe für dieses
// Schema schlägt der Fetch fremdstämmig fehl, auch wenn <img>/<canvas> das Schema längst nutzen.
protocol.registerSchemesAsPrivileged([
  {
    scheme: 'notes-asset',
    privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true }
  }
])

let win: BrowserWindow | null = null

/**
 * Nur eine Instanz: Das Nextcloud-Programm öffnet eine heruntergeladene Datei danach im
 * Standardprogramm ihres Typs. Ist das Project Notes (siehe Dateizuordnung im Paket), landet der
 * Aufruf hier in der laufenden Instanz — statt in einem Texteditor oder einem zweiten Fenster.
 */
const gotLock = app.requestSingleInstanceLock()
if (!gotLock) app.quit()

const ARCHIVE_EXT = '.projectnotes'

function archivesIn(argv: string[]): string[] {
  return argv.filter((a) => !a.startsWith('-') && a.toLowerCase().endsWith(ARCHIVE_EXT))
}

function handleExternal(argv: string[]): void {
  if (!win || win.isDestroyed()) return
  if (win.isMinimized()) win.restore()
  for (const file of archivesIn(argv)) void importExternalFile(win, file)
}

app.on('second-instance', (_e, argv) => handleExternal(argv))
app.on('open-file', (e, file) => {
  e.preventDefault()
  if (file.toLowerCase().endsWith(ARCHIVE_EXT)) handleExternal([file])
})

function createWindow(): BrowserWindow {
  const window = new BrowserWindow({
    width: 1440,
    height: 920,
    minWidth: 900,
    minHeight: 600,
    show: false,
    autoHideMenuBar: true,
    backgroundColor: '#f4f5f7',
    title: 'Project Notes',
    webPreferences: {
      preload: join(import.meta.dirname, '../preload/index.mjs'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: false
    }
  })

  // Automatisierte Tests starten mit --notes-hidden, damit dabei nichts auf dem Bildschirm aufgeht.
  if (!app.commandLine.hasSwitch('notes-hidden')) {
    window.on('ready-to-show', () => window.show())
  }
  installDisplayRecovery(window)
  window.webContents.setWindowOpenHandler(({ url }) => {
    // Nur Web- und Mailadressen: eine file:- oder andere Schema-URL aus einer synchronisierten
    // Seite soll nicht das System etwas starten lassen.
    if (/^(https?:|mailto:)/i.test(url)) void shell.openExternal(url)
    return { action: 'deny' }
  })

  // Läuft gerade eine Tonaufnahme (Mitschnitt einer Lektion), soll ein Klick auf "X" sie nicht
  // stillschweigend verwerfen — erst nachfragen, dann ggf. wirklich schliessen.
  window.on('close', (e) => {
    if (!isRecordingActive()) return
    e.preventDefault()
    const choice = dialog.showMessageBoxSync(window, {
      type: 'warning',
      buttons: ['Abbrechen', 'Trotzdem schliessen'],
      defaultId: 0,
      cancelId: 0,
      message: 'Eine Aufnahme läuft noch.',
      detail: 'Wenn du jetzt schliesst, geht die Aufnahme verloren.'
    })
    if (choice === 1) window.destroy()
  })

  const devUrl = process.env['ELECTRON_RENDERER_URL']
  if (devUrl) window.loadURL(devUrl)
  else window.loadFile(join(import.meta.dirname, '../renderer/index.html'))

  return window
}

/**
 * Beantwortet eine Bereichsanfrage (Range) selbst. net.fetch() liefert file:-URLs immer am Stück
 * und ohne Accept-Ranges — ein <audio>/<video>-Element hält die Quelle damit für nicht spulbar:
 * die Fortschrittsleiste bleibt tot und das Ermitteln der Dauer einer MediaRecorder-Datei (die
 * ihre Länge nicht im Header stehen hat) scheitert, weil dafür ans Ende gesprungen werden muss.
 *
 * Gibt null zurück, wenn kein brauchbarer Range-Header anliegt — dann bleibt es beim bisherigen
 * net.fetch(), das Content-Type & Co. aus der Dateiendung ableitet.
 */
async function rangeResponse(request: Request, file: string): Promise<Response | null> {
  const header = request.headers.get('range')
  if (!header) return null
  const match = /^bytes=(\d*)-(\d*)$/.exec(header.trim())
  if (!match) return null

  let size: number
  try {
    const info = await stat(file)
    if (!info.isFile()) return null
    size = info.size
  } catch {
    return null
  }

  // "bytes=-500" meint die letzten 500 Bytes, "bytes=500-" alles ab 500.
  const suffix = match[1] === ''
  const start = suffix ? Math.max(0, size - Number(match[2] || 0)) : Number(match[1])
  const end = suffix || match[2] === '' ? size - 1 : Math.min(Number(match[2]), size - 1)
  if (!Number.isFinite(start) || start >= size || end < start) {
    return new Response(null, { status: 416, headers: { 'Content-Range': `bytes */${size}` } })
  }

  // Node- und DOM-ReadableStream sind für TypeScript zwei getrennte Typen, zur Laufzeit derselbe.
  const stream = Readable.toWeb(
    createReadStream(file, { start, end })
  ) as unknown as ReadableStream<Uint8Array>
  return new Response(stream, {
    status: 206,
    headers: {
      'Accept-Ranges': 'bytes',
      'Content-Range': `bytes ${start}-${end}/${size}`,
      'Content-Length': String(end - start + 1),
      'Content-Type': mediaTypeOf(file)
    }
  })
}

/** Grober Content-Type nur für die Bereichsantwort — Chromium schnüffelt bei Medien ohnehin
 *  am Container, aber ein völlig fehlender Typ lässt es die Antwort verwerfen. */
function mediaTypeOf(file: string): string {
  const ext = file.slice(file.lastIndexOf('.') + 1).toLowerCase()
  const types: Record<string, string> = {
    webm: 'audio/webm',
    ogg: 'audio/ogg',
    opus: 'audio/ogg',
    mp3: 'audio/mpeg',
    m4a: 'audio/mp4',
    wav: 'audio/wav',
    pdf: 'application/pdf',
    png: 'image/png',
    jpg: 'image/jpeg',
    jpeg: 'image/jpeg',
    gif: 'image/gif',
    webp: 'image/webp',
    svg: 'image/svg+xml'
  }
  return types[ext] ?? 'application/octet-stream'
}

app.whenReady().then(async () => {
  if (!gotLock) return
  // Mikrofon für die Tonaufnahme freigeben, alles andere (Kamera etc.) bleibt beim
  // Electron-Standard verweigert — die App braucht nie mehr als Audio.
  // mediaTypes fehlt je nach Aufrufweg ganz — dann darf die Abfrage nicht stillschweigend als
  // "kein Audio" durchfallen, sonst scheitert getUserMedia() mit NotAllowedError und die App
  // meldet nur "Kein Zugriff aufs Mikrofon möglich". Verweigert wird deshalb nur, was
  // ausdrücklich Video will.
  session.defaultSession.setPermissionRequestHandler((_wc, permission, callback, details) => {
    const wantsVideo = 'mediaTypes' in details && details.mediaTypes?.includes('video')
    callback(permission === 'media' && !wantsVideo)
  })
  session.defaultSession.setPermissionCheckHandler(
    (_wc, permission, _origin, details) => permission === 'media' && details.mediaType !== 'video'
  )

  protocol.handle('notes-asset', async (request) => {
    const relPath = decodeURIComponent(new URL(request.url).pathname).replace(/^\/+/, '')
    // Der Vault-Pfad beginnt mit der Kennung des Speicherorts; absPath() weist Ausbrüche ab.
    let target: string
    try {
      target = vault.absPath(relPath)
    } catch {
      return new Response('Nicht im Vault erreichbar', { status: 404 })
    }
    await ensureLocal(target).catch(() => {})
    const ranged = await rangeResponse(request, target)
    return ranged ?? net.fetch(pathToFileURL(target).toString())
  })

  win = createWindow()
  registerIpc(win)
  startUpdates(win)
  await applySpaces(win).catch(() => undefined)
  // Erst wenn das Fenster steht: Suchtext aller Seiten vorladen.
  setTimeout(() => void warmSearchCache(), 4000)

  // Beim Start mit einer .projectnotes-Datei: erst importieren, wenn das Fenster zuhört.
  const startup = archivesIn(process.argv.slice(1))
  if (startup.length) {
    const target = win
    target.webContents.once('did-finish-load', () => {
      setTimeout(() => startup.forEach((f) => void importExternalFile(target, f)), 1500)
    })
  }

  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) win = createWindow()
  })
})

app.on('window-all-closed', async () => {
  await stopWatching()
  if (process.platform !== 'darwin') app.quit()
})
