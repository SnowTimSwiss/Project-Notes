import { app, powerMonitor, type BrowserWindow } from 'electron'
import { CH } from '../shared/ipc.js'

/**
 * Erholung nach einem GPU-Reset.
 *
 * Auf diesem Rechner (Radeon RX 6700 XT, Wayland) setzt der amdgpu-Treiber die Karte beim
 * Aufwachen aus dem Standby hart zurück:
 *
 *     PM: suspend entry (deep)
 *     ACPI: PM: Waking up from system sleep state S3
 *     amdgpu 0000:03:00.0: MODE1 reset
 *
 * Chromium verliert dabei seine GPU-Kontexte. Das Fenster zeigt danach eine weiße Fläche oder
 * einen eingefrorenen alten Frame, weil es auf eine Textur zeichnet, die es nicht mehr gibt —
 * dasselbe Symptom kennt man von Firefox/LibreWolf. Von allein merkt Chromium das nicht immer,
 * deshalb stoßen wir den Neuaufbau selbst an: erst einen vollständigen Repaint, dann — falls das
 * nicht reicht — eine Größenänderung um ein Pixel, die eine frische Zeichenfläche erzwingt.
 */

/** Der Compositor gibt die Fläche oft erst kurz nach dem Aufwachen wieder her. */
const RETRY_DELAYS_MS = [0, 500, 2000]

export function installDisplayRecovery(win: BrowserWindow): void {
  const timers = new Set<NodeJS.Timeout>()

  /** Erzwingt eine neue Puffergröße; das Zurücksetzen bleibt für das Auge unsichtbar. */
  const nudgeSize = (): void => {
    if (win.isDestroyed() || win.isMinimized()) return
    if (win.isMaximized() || win.isFullScreen() || !win.isResizable()) return
    const bounds = win.getBounds()
    win.setBounds({ ...bounds, height: bounds.height + 1 })
    const timer = setTimeout(() => {
      timers.delete(timer)
      if (!win.isDestroyed()) win.setBounds(bounds)
    }, 80)
    timers.add(timer)
  }

  const restore = (reason: string, withNudge: boolean): void => {
    if (win.isDestroyed()) return
    console.log(`[display] Fensterinhalt wird neu aufgebaut (${reason})`)
    for (const delay of RETRY_DELAYS_MS) {
      const run = (): void => {
        timers.delete(timer)
        if (win.isDestroyed()) return
        win.webContents.invalidate()
        // Der Renderer muss seine Canvas-Ebenen selbst neu zeichnen: deren Inhalt ist weg.
        win.webContents.send(CH.displayRestore)
        if (withNudge && delay > 0) nudgeSize()
      }
      const timer = setTimeout(run, delay)
      timers.add(timer)
    }
  }

  powerMonitor.on('resume', () => restore('Standby beendet', true))
  powerMonitor.on('unlock-screen', () => restore('Bildschirm entsperrt', false))

  // Stirbt der GPU-Prozess, startet Chromium ihn neu — die alten Frames bleiben trotzdem stehen.
  app.on('child-process-gone', (_event, details) => {
    if (details.type === 'GPU') restore('GPU-Prozess neu gestartet', true)
  })

  // Notausgang von Hand, falls doch einmal etwas hängen bleibt.
  win.webContents.on('before-input-event', (_event, input) => {
    if (input.type === 'keyDown' && input.key === 'F5') restore('F5 gedrückt', true)
  })

  win.on('closed', () => {
    for (const timer of timers) clearTimeout(timer)
    timers.clear()
  })
}
