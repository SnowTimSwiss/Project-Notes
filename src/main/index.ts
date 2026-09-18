import { join, resolve, sep } from 'node:path'
import { pathToFileURL } from 'node:url'
import { app, BrowserWindow, dialog, net, protocol, session, shell } from 'electron'
import { installDisplayRecovery } from './display.js'
import { isRecordingActive, registerIpc } from './ipc.js'
import * as settings from './settings.js'
import * as vault from './vault.js'
import { startWatching, stopWatching } from './watcher.js'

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
    shell.openExternal(url)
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

app.whenReady().then(async () => {
  // Mikrofon für die Tonaufnahme freigeben, alles andere (Kamera etc.) bleibt beim
  // Electron-Standard verweigert — die App braucht nie mehr als Audio.
  session.defaultSession.setPermissionRequestHandler((_wc, permission, callback, details) => {
    callback(permission === 'media' && (details.mediaTypes?.every((t) => t === 'audio') ?? false))
  })
  session.defaultSession.setPermissionCheckHandler(
    (_wc, permission, _origin, details) => permission === 'media' && details.mediaType !== 'video'
  )

  protocol.handle('notes-asset', (request) => {
    const root = vault.getRoot()
    if (!root) return new Response('Kein Vault geöffnet', { status: 404 })
    const relPath = decodeURIComponent(new URL(request.url).pathname).replace(/^\/+/, '')
    const target = resolve(root, relPath)
    if (target !== root && !target.startsWith(root + sep)) {
      return new Response('Pfad außerhalb des Vaults', { status: 403 })
    }
    return net.fetch(pathToFileURL(target).toString())
  })

  win = createWindow()
  registerIpc(win)

  const saved = (await settings.load()).vaultPath
  if (saved) {
    await vault.ensureVault(saved).catch(() => undefined)
    if (vault.getRoot()) await startWatching(saved, win)
  }

  app.on('activate', () => {
    if (BrowserWindow.getAllWindows().length === 0) win = createWindow()
  })
})

app.on('window-all-closed', async () => {
  await stopWatching()
  if (process.platform !== 'darwin') app.quit()
})
