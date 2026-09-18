import { resolve } from 'node:path'
import { dialog, ipcMain, shell, type BrowserWindow } from 'electron'
import type { AiInvokeResult, AiSettings, AskContext, Page } from '../shared/types.js'
import { CH } from '../shared/ipc.js'
import * as vault from './vault.js'
import * as settings from './settings.js'
import { searchVault } from './search.js'
import { markSelfWrite, startWatching } from './watcher.js'
import { ask, cancelRun, resetConversation } from './ai/agent.js'
import { undoLastTurn } from './ai/journal.js'
import { providerFor } from './ai/provider.js'

/** Vom Renderer per notifyRecording() gemeldet — index.ts fragt beim Fensterschliessen nach,
 *  statt eine laufende Tonaufnahme kommentarlos zu verwerfen. */
let recordingActive = false

export function isRecordingActive(): boolean {
  return recordingActive
}

export function registerIpc(win: BrowserWindow): void {
  ipcMain.handle(CH.vaultPath, () => vault.getRoot())

  ipcMain.handle(CH.vaultChoose, async () => {
    const res = await dialog.showOpenDialog(win, {
      title: 'Notiz-Ordner wählen (z. B. im Nextcloud-Verzeichnis)',
      properties: ['openDirectory', 'createDirectory'],
      buttonLabel: 'Ordner verwenden'
    })
    if (res.canceled || !res.filePaths[0]) return null
    const path = res.filePaths[0]
    await vault.ensureVault(path)
    await settings.patch({ vaultPath: path })
    await startWatching(path, win)
    return path
  })

  ipcMain.handle(CH.treeRead, () => (vault.getRoot() ? vault.readTree() : null))
  ipcMain.handle(CH.notebookCreate, (_e, name: string) => vault.createNotebook(name))
  ipcMain.handle(CH.sectionCreate, (_e, path: string, name: string) =>
    vault.createSection(path, name)
  )
  ipcMain.handle(CH.pageCreate, (_e, path: string, title: string) => vault.createPage(path, title))
  ipcMain.handle(CH.pageRead, (_e, file: string) => vault.readPage(file))

  ipcMain.handle(CH.pageWrite, (_e, file: string, page: Page, expectedMtimeMs: number | null) => {
    const root = vault.getRoot()
    if (root) markSelfWrite(resolve(root, file))
    return vault.writePage(file, page, expectedMtimeMs)
  })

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

  ipcMain.handle(CH.entryRename, (_e, path: string, name: string) => vault.renameEntry(path, name))
  ipcMain.handle(CH.pageMove, (_e, file: string, targetSectionPath: string) =>
    vault.movePage(file, targetSectionPath)
  )
  ipcMain.handle(CH.entryTrash, (_e, path: string) => vault.trashEntry(path))
  ipcMain.handle(CH.entrySetColor, (_e, path: string, color: string | null) =>
    vault.setColor(path, color)
  )
  ipcMain.handle(CH.orderSet, (_e, path: string, order: string[]) => vault.setOrder(path, order))

  ipcMain.handle(CH.searchQuery, (_e, query: string) => (vault.getRoot() ? searchVault(query) : []))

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
      const timer = setTimeout(() => {
        pendingInvokes.delete(id)
        reject(new Error(`Der Renderer hat „${kind}" nicht beantwortet.`))
      }, INVOKE_TIMEOUT_MS)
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
}
