import { resolve } from 'node:path'
import { dialog, ipcMain, shell, type BrowserWindow } from 'electron'
import type { Page } from '../shared/types.js'
import { CH } from '../shared/ipc.js'
import * as vault from './vault.js'
import * as settings from './settings.js'
import { searchVault } from './search.js'
import { markSelfWrite, startWatching } from './watcher.js'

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
}
