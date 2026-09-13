/**
 * Startet die App, steuert sie über das Chrome DevTools Protocol und legt einen Screenshot ab.
 * Damit lassen sich UI-Änderungen und sogar Stift-Eingaben (mit Druck) ohne Hardware prüfen.
 *
 *   node scripts/screenshot.mjs --out /tmp/shot.png --user-data-dir /tmp/ud --pen --wait 1500
 */
import { spawn } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { resolve as resolvePath } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const args = process.argv.slice(2)
const flag = (name) => args.includes(name)
const opt = (name, fallback) => {
  const i = args.indexOf(name)
  return i >= 0 ? args[i + 1] : fallback
}
/** JS entweder direkt oder aus einer Datei — spart das Zitieren durch mehrere Shells. */
const script = (name, fallback = null) => {
  const file = opt(`${name}-file`, null)
  return file ? readFileSync(file, 'utf8') : opt(name, fallback)
}

const out = opt('--out', '/tmp/project-notes.png')
const userDataDir = opt('--user-data-dir', null)
const evalJs = script('--eval')
const waitMs = Number(opt('--wait', '1600'))
const port = Number(opt('--port', '9333'))

const electron = spawn(
  './node_modules/electron/dist/electron',
  [
    'out/main/index.js',
    `--remote-debugging-port=${port}`,
    // Standard: kein sichtbares Fenster, damit Tests nichts auf den Bildschirm werfen.
    // Das Ozone-Backend "headless" startet auf diesem Rechner nicht durch (app.whenReady()
    // feuert nie), deshalb X11/XWayland mit einem Fenster, das nie angezeigt wird.
    ...(flag('--show') ? [] : ['--ozone-platform=x11', '--notes-hidden']),
    ...(userDataDir ? [`--user-data-dir=${userDataDir}`] : [])
  ],
  { stdio: ['ignore', 'pipe', 'pipe'] }
)

const logs = []
electron.stderr.on('data', (d) => logs.push(String(d)))
electron.stdout.on('data', (d) => logs.push(String(d)))

async function findTarget() {
  for (let i = 0; i < 60; i++) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/list`)
      const targets = await res.json()
      const page = targets.find((t) => t.type === 'page' && t.webSocketDebuggerUrl)
      if (page) return page
    } catch {
      // DevTools-Endpunkt ist noch nicht oben
    }
    await sleep(250)
  }
  throw new Error('Kein DevTools-Target gefunden')
}

const target = await findTarget()
const ws = new WebSocket(target.webSocketDebuggerUrl)
await new Promise((resolve, reject) => {
  ws.onopen = resolve
  ws.onerror = reject
})

let nextId = 0
const pending = new Map()
ws.onmessage = (event) => {
  const msg = JSON.parse(event.data)
  const resolve = pending.get(msg.id)
  if (resolve) {
    pending.delete(msg.id)
    resolve(msg)
  }
}
const send = (method, params = {}) =>
  new Promise((resolve) => {
    const id = ++nextId
    pending.set(id, resolve)
    ws.send(JSON.stringify({ id, method, params }))
  })

await send('Runtime.enable')
await send('Page.enable')
await sleep(waitMs)

// Konsolenfehler des Renderers einsammeln, statt sie zu übersehen.
const consoleErrors = []
ws.addEventListener('message', (event) => {
  const msg = JSON.parse(event.data)
  if (msg.method === 'Runtime.exceptionThrown') {
    consoleErrors.push(msg.params.exceptionDetails.exception?.description ?? 'Exception')
  }
})

if (evalJs) {
  const res = await send('Runtime.evaluate', { expression: evalJs, awaitPromise: true, returnByValue: true })
  console.log('eval:', JSON.stringify(res.result?.result?.value ?? res.result, null, 2))
  await sleep(400)
}

// Dateien in den versteckten <input type="file"> legen — so lässt sich der Import ohne den
// nativen Dateidialog testen.
const filePath = opt('--file', null)
if (filePath) {
  const doc = await send('DOM.getDocument', { depth: 1 })
  const node = await send('DOM.querySelector', {
    nodeId: doc.result.root.nodeId,
    selector: 'input[type=file]'
  })
  await send('DOM.setFileInputFiles', {
    files: [resolvePath(filePath)],
    nodeId: node.result.nodeId
  })
  await sleep(Number(opt('--file-wait', '3000')))
}

if (flag('--pen')) {
  const startX = Number(opt('--pen-x', '520'))
  const startY = Number(opt('--pen-y', '320'))
  const pen = (type, x, y, force) =>
    send('Input.dispatchMouseEvent', {
      type,
      x,
      y,
      button: 'left',
      buttons: type === 'mouseReleased' ? 0 : 1,
      pointerType: 'pen',
      force,
      clickCount: 1
    })

  await pen('mousePressed', startX, startY, 0.15)
  for (let i = 1; i <= 40; i++) {
    const t = i / 40
    await pen(
      'mouseMoved',
      startX + t * 420,
      startY + Math.sin(t * Math.PI * 2) * 90,
      0.15 + 0.8 * Math.sin(t * Math.PI)
    )
    await sleep(8)
  }
  await pen('mouseReleased', startX + 420, startY, 0.1)
  await sleep(1200) // Autosave (800 ms) abwarten
}

if (flag('--click')) {
  const x = Number(opt('--click-x', '700'))
  const y = Number(opt('--click-y', '600'))
  for (const type of ['mousePressed', 'mouseReleased']) {
    await send('Input.dispatchMouseEvent', {
      type,
      x,
      y,
      button: 'left',
      buttons: type === 'mousePressed' ? 1 : 0,
      pointerType: 'mouse',
      clickCount: 1
    })
  }
  await sleep(250)
  const text = opt('--type', null)
  if (text) {
    await send('Input.insertText', { text })
    await sleep(1200)
  }
}

// Einzelne Taste schicken — z.B. F5 für den erzwungenen Neuaufbau des Fensterinhalts.
const key = opt('--key', null)
if (key) {
  const codes = { F5: 116, Escape: 27, Enter: 13 }
  for (const type of ['rawKeyDown', 'keyUp']) {
    await send('Input.dispatchKeyEvent', {
      type,
      key,
      code: key,
      windowsVirtualKeyCode: codes[key] ?? 0,
      nativeVirtualKeyCode: codes[key] ?? 0
    })
  }
  await sleep(Number(opt('--key-wait', '2600')))
}

const evalAfter = script('--eval-after')
if (evalAfter) {
  const res = await send('Runtime.evaluate', {
    expression: evalAfter,
    awaitPromise: true,
    returnByValue: true
  })
  console.log('eval-after:', JSON.stringify(res.result?.result?.value ?? res.result, null, 2))
}

// Ein nie angezeigtes Fenster liefert nicht immer einen Frame; dann reichen die eval-Ergebnisse.
if (!flag('--no-shot')) {
  const shot = await Promise.race([
    send('Page.captureScreenshot', { format: 'png' }),
    sleep(8000).then(() => null)
  ])
  if (shot?.result?.data) {
    writeFileSync(out, Buffer.from(shot.result.data, 'base64'))
    console.log('Screenshot:', out)
  } else {
    console.log('Screenshot: kein Frame erhalten (unsichtbares Fenster)')
  }
}
if (consoleErrors.length) console.log('Renderer-Fehler:', consoleErrors)

const mainLines = logs.join('').split('\n').filter(Boolean)
const interesting = flag('--logs') ? mainLines : mainLines.filter((l) => l.includes('[display]'))
if (interesting.length) console.log('Main-Log:\n  ' + interesting.join('\n  '))

ws.close()
electron.kill('SIGTERM')
await sleep(300)
process.exit(0)
