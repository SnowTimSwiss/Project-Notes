import { promises as fs } from 'node:fs'
import { basename, resolve } from 'node:path'
import { dialog, ipcMain, shell, type BrowserWindow } from 'electron'
import { ulid } from 'ulid'
import type { AiInvokeResult, AiSettings, AskContext, Page, PageDelta, SpaceInfo } from '../shared/types.js'
import { CH } from '../shared/ipc.js'
import * as vault from './vault.js'
import * as archive from './archive.js'
import { buildPdf } from './pdf.js'
import * as settings from './settings.js'
import { searchVault } from './search.js'
import { listTags, retagOnDisk } from './tags.js'
import type { TagId } from '../shared/tags.js'
import { markSelfWrite, startWatching } from './watcher.js'
import { installNow, openDownload, restartApp } from './updater.js'
import { probeProfile } from './ai/probe.js'
import { ask, cancelRun, resetConversation } from './ai/agent.js'
import { undoLastTurn } from './ai/journal.js'
import { providerFor } from './ai/provider.js'

/** Vom Renderer per notifyRecording() gemeldet — index.ts fragt beim Fensterschliessen nach,
 *  statt eine laufende Tonaufnahme kommentarlos zu verwerfen. */
let recordingActive = false

export function isRecordingActive(): boolean {
  return recordingActive
}

/**
 * Liest die gespeicherten Speicherorte, richtet sie im Vault ein und hängt den Dateiwächter an
 * alle erreichbaren. Nach jeder Änderung an der Liste läuft das erneut.
 */
async function loadSpaces(win: BrowserWindow): Promise<void> {
  const entries = await settings.spaceEntries()
  vault.setDeviceTag(await settings.deviceTag())
  await Promise.all(entries.map((e) => vault.initSpace(resolve(e.path))))
  await vault.configureSpaces(entries)
  await startWatching(vault.reachableSpaces(), win)
}

/** Der Baum-Abruf wartet darauf, damit der Renderer beim Start nie eine leere Liste sieht. */
let spacesReady: Promise<void> = Promise.resolve()

export function applySpaces(win: BrowserWindow): Promise<void> {
  spacesReady = loadSpaces(win)
  return spacesReady
}

/** Zwei Speicherorte dürfen gleich heissen (zwei „Notizen“-Ordner) — dann bekommt der zweite eine Nummer. */
function uniqueSpaceName(taken: string[], wanted: string): string {
  if (!taken.includes(wanted)) return wanted
  let n = 2
  while (taken.includes(`${wanted} (${n})`)) n++
  return `${wanted} (${n})`
}

function cleanSpaceName(raw: string): string {
  return raw.replace(/[\x00-\x1f\x7f/\\]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 60)
}

export function registerIpc(win: BrowserWindow): void {
  ipcMain.handle(CH.spaceAdd, async (): Promise<SpaceInfo | null> => {
    const res = await dialog.showOpenDialog(win, {
      title: 'Speicherort wählen (z. B. der Notiz-Ordner in der Nextcloud)',
      properties: ['openDirectory', 'createDirectory'],
      buttonLabel: 'Ordner verwenden'
    })
    if (res.canceled || !res.filePaths[0]) return null
    const path = resolve(res.filePaths[0])

    const entries = await settings.spaceEntries()
    // Derselbe Ordner zweimal hinzugefügt ergibt zwei Speicherorte, die auf dieselben Dateien zeigen.
    const known = entries.find((e) => resolve(e.path) === path)
    if (known) return (await vault.spaceInfos()).find((s) => s.id === known.id) ?? null

    const entry = {
      id: ulid(),
      name: uniqueSpaceName(
        entries.map((e) => e.name),
        cleanSpaceName(basename(path)) || 'Speicherort'
      ),
      path
    }
    await settings.setSpaceEntries([...entries, entry])
    await applySpaces(win)
    return (await vault.spaceInfos()).find((s) => s.id === entry.id) ?? null
  })

  ipcMain.handle(CH.spaceRename, async (_e, id: string, name: string) => {
    const entries = await settings.spaceEntries()
    const cleaned = cleanSpaceName(name)
    if (!cleaned) return
    await settings.setSpaceEntries(entries.map((e) => (e.id === id ? { ...e, name: cleaned } : e)))
    await applySpaces(win)
  })

  // Entfernt nur den Eintrag. Die Dateien bleiben im Ordner, wo sie liegen.
  ipcMain.handle(CH.spaceRemove, async (_e, id: string) => {
    const entries = await settings.spaceEntries()
    await settings.setSpaceEntries(entries.filter((e) => e.id !== id))
    await applySpaces(win)
  })

  ipcMain.handle(CH.treeRead, async () => {
    await spacesReady.catch(() => undefined)
    return vault.readTree()
  })
  ipcMain.handle(CH.notebookCreate, (_e, name: string, spaceId: string) =>
    vault.createNotebook(name, spaceId)
  )
  ipcMain.handle(CH.sectionCreate, (_e, path: string, name: string) =>
    vault.createSection(path, name)
  )
  ipcMain.handle(CH.pageCreate, (_e, path: string, title: string) => vault.createPage(path, title))
  ipcMain.handle(CH.pageRead, (_e, file: string) => vault.readPage(file))

  ipcMain.handle(CH.pageWrite, (_e, file: string, page: Page, expectedMtimeMs: number | null) => {
    markSelfWrite(vault.absPath(file))
    return vault.writePage(file, page, expectedMtimeMs, markSelfWrite)
  })

  ipcMain.handle(
    CH.pageWriteDelta,
    (_e, file: string, delta: PageDelta, expectedMtimeMs: number | null) => {
      markSelfWrite(vault.absPath(file))
      return vault.writePageDelta(file, delta, expectedMtimeMs, markSelfWrite)
    }
  )

  ipcMain.handle(CH.assetImport, (_e, sectionPath: string, bytes: Uint8Array, ext: string) =>
    vault.importAsset(sectionPath, bytes, ext)
  )

  // Anlagen öffnet das Betriebssystem; shell.openPath liefert bei Erfolg einen leeren String.
  ipcMain.handle(CH.assetOpen, (_e, sectionPath: string, asset: string) =>
    shell.openPath(vault.assetFile(sectionPath, asset))
  )

  ipcMain.handle(CH.assetRead, (_e, sectionPath: string, asset: string) =>
    vault.readAsset(sectionPath, asset)
  )

  ipcMain.handle(CH.assetSize, (_e, sectionPath: string, asset: string) => vault.assetSize(sectionPath, asset))
  ipcMain.handle(CH.assetReadRange, (_e, sectionPath: string, asset: string, start: number, end: number) =>
    vault.readAssetRange(sectionPath, asset, start, end)
  )

  ipcMain.handle(CH.entryRename, (_e, path: string, name: string) => vault.renameEntry(path, name))
  ipcMain.handle(CH.pageMove, (_e, file: string, targetSectionPath: string) =>
    vault.movePage(file, targetSectionPath)
  )
  ipcMain.handle(CH.notebookMove, (_e, path: string, spaceId: string) =>
    vault.moveNotebook(path, spaceId)
  )

  ipcMain.handle(CH.notebookExport, async (_e, path: string): Promise<string | null> => {
    const name = path.split('/').at(-1) ?? 'Notizbuch'
    const res = await dialog.showSaveDialog(win, {
      title: 'Notizbuch exportieren',
      defaultPath: `${name}.projectnotes`,
      filters: [{ name: 'Project-Notes-Notizbuch', extensions: ['projectnotes'] }]
    })
    if (res.canceled || !res.filePath) return null
    await archive.exportNotebook(path, res.filePath)
    return res.filePath
  })

  ipcMain.handle(CH.notebookImport, async (_e, spaceId: string): Promise<string | null> => {
    const res = await dialog.showOpenDialog(win, {
      title: 'Notizbuch importieren',
      properties: ['openFile'],
      filters: [{ name: 'Project-Notes-Notizbuch', extensions: ['projectnotes'] }]
    })
    if (res.canceled || !res.filePaths[0]) return null
    return archive.importNotebook(res.filePaths[0], spaceId)
  })

  ipcMain.handle(CH.pdfSave, async (_e, name: string, images: string[]): Promise<string | null> => {
    const res = await dialog.showSaveDialog(win, {
      title: 'Als PDF exportieren',
      defaultPath: `${name.replace(/[\x00-\x1f\x7f/\\]/g, ' ').trim() || 'Notizen'}.pdf`,
      filters: [{ name: 'PDF', extensions: ['pdf'] }]
    })
    if (res.canceled || !res.filePath) return null
    await fs.writeFile(res.filePath, buildPdf(images))
    return res.filePath
  })

  ipcMain.handle(CH.entryTrash, (_e, path: string) => vault.trashEntry(path))
  ipcMain.handle(CH.entrySetColor, (_e, path: string, color: string | null) =>
    vault.setColor(path, color)
  )
  ipcMain.handle(CH.orderSet, (_e, path: string, order: string[]) => vault.setOrder(path, order))

  ipcMain.handle(CH.searchQuery, (_e, query: string) => searchVault(query))
  ipcMain.handle(CH.tagsList, () => listTags())
  ipcMain.handle(CH.tagSet, (_e, file: string, elId: string, index: number, tag: TagId) => {
    markSelfWrite(vault.absPath(file))
    return retagOnDisk(file, elId, index, tag)
  })

  ipcMain.handle(CH.updateInstall, () => installNow())
  ipcMain.handle(CH.updateRestart, () => restartApp())
  ipcMain.handle(CH.updateOpen, () => openDownload())

  ipcMain.on(CH.recordingActive, (_e, active: boolean) => {
    recordingActive = active
  })

  registerAiIpc(win)
}

/**
 * Anfragen des Hauptprozesses **an** den Renderer. Electron kennt dafür kein invoke(), also von
 * Hand: jede Anfrage bekommt eine Nummer, der Renderer schickt das Ergebnis unter derselben
 * Nummer zurück. Gebraucht wird das für die zwei Dinge, die nur der Renderer kann — eine Seite
 * rastern und die gerade offene Seite über den Store ändern.
 */
let invokeSeq = 0
const pendingInvokes = new Map<
  number,
  { resolve: (value: unknown) => void; reject: (err: Error) => void; timer: NodeJS.Timeout }
>()

/** Reissleine, falls der Renderer eine Anfrage nie beantwortet (Neuladen mitten im Lauf). */
const INVOKE_TIMEOUT_MS = 30_000
const CONFIRM_TIMEOUT_MS = 15 * 60_000

function registerAiIpc(win: BrowserWindow): void {
  ipcMain.on(CH.aiInvokeResult, (_e, result: AiInvokeResult) => {
    const pending = pendingInvokes.get(result.id)
    if (!pending) return
    pendingInvokes.delete(result.id)
    clearTimeout(pending.timer)
    if (result.ok) pending.resolve(result.value)
    else pending.reject(new Error(result.error ?? 'Der Renderer meldete einen Fehler.'))
  })

  const invokeRenderer = <T,>(kind: string, payload: Record<string, unknown>): Promise<T> =>
    new Promise<T>((resolvePromise, reject) => {
      if (win.isDestroyed()) {
        reject(new Error('Fenster ist zu.'))
        return
      }
      const id = ++invokeSeq
      // Eine Rückfrage an den Benutzer (Änderung bestätigen) darf dauern — er liest ja erst.
      const timer = setTimeout(() => {
        pendingInvokes.delete(id)
        reject(new Error(`Der Renderer hat „${kind}" nicht beantwortet.`))
      }, kind === 'confirmChanges' ? CONFIRM_TIMEOUT_MS : INVOKE_TIMEOUT_MS)
      pendingInvokes.set(id, {
        resolve: resolvePromise as (value: unknown) => void,
        reject,
        timer
      })
      win.webContents.send(CH.aiInvoke, { id, kind, payload })
    })

  ipcMain.handle(CH.aiAsk, async (_e, prompt: string, context: AskContext) => {
    await ask(prompt, context, {
      emit: (event) => {
        if (!win.isDestroyed()) win.webContents.send(CH.aiEvent, event)
      },
      invokeRenderer
    })
  })

  ipcMain.on(CH.aiCancel, () => cancelRun())
  ipcMain.on(CH.aiReset, () => resetConversation())

  // Der Rückweg braucht denselben Draht in den Renderer wie die Werkzeuge: eine offene Seite
  // muss über ihren Store zurückgesetzt werden, damit das Fenster nicht auseinanderläuft.
  ipcMain.handle(CH.aiUndo, () =>
    undoLastTurn({ invokeRenderer, signal: new AbortController().signal })
  )

  // Ins Fenster geht die Profilliste *ohne* Schlüssel; zurück darf ein Profil ohne apiKey
  // kommen, dann bleibt der gespeicherte stehen (siehe settings.setAiSettings).
  ipcMain.handle(CH.aiSettingsGet, () => settings.aiSettingsForRenderer())
  ipcMain.handle(CH.aiSettingsSet, (_e, next: AiSettings) => settings.setAiSettings(next))

  ipcMain.handle(CH.aiActiveSet, async (_e, id: string) => {
    const cfg = await settings.aiSettings()
    if (cfg.profiles.some((p) => p.id === id)) await settings.setAiSettings({ ...cfg, activeId: id })
  })

  ipcMain.handle(CH.aiModels, async (_e, profileId?: string) => {
    const cfg = await settings.profileById(profileId)
    return providerFor(cfg).listModels()
  })
  ipcMain.handle(CH.aiProbe, async (_e, profileId: string) => probeProfile(await settings.profileById(profileId)))
}

/**
 * Eine von aussen geöffnete .projectnotes-Datei (Doppelklick, „Öffnen mit") wird als neues
 * Notizbuch im ersten erreichbaren Speicherort angelegt.
 */
export async function importExternalFile(win: BrowserWindow, file: string): Promise<void> {
  const tell = (text: string): void => {
    if (!win.isDestroyed()) win.webContents.send(CH.appNotice, text)
  }
  try {
    await spacesReady.catch(() => undefined)
    const target = vault.reachableSpaces()[0]
    if (!target) {
      tell('Richte zuerst einen Speicherort ein, dann kannst du importieren.')
      return
    }
    const created = await archive.importNotebook(file, target.id)
    if (!win.isDestroyed()) win.webContents.send(CH.vaultChanged, { kind: 'tree' })
    tell(`Notizbuch „${created.split('/').at(-1)}“ importiert.`)
  } catch (err) {
    tell(`Import fehlgeschlagen: ${err instanceof Error ? err.message : String(err)}`)
  }
}
