import { contextBridge, ipcRenderer } from 'electron'
import { CH } from '../shared/ipc.js'
import type { Page, PlatformApi, VaultChange } from '../shared/types.js'

const api: PlatformApi = {
  getVaultPath: () => ipcRenderer.invoke(CH.vaultPath),
  chooseVault: () => ipcRenderer.invoke(CH.vaultChoose),
  readTree: () => ipcRenderer.invoke(CH.treeRead),

  createNotebook: (name) => ipcRenderer.invoke(CH.notebookCreate, name),
  createSection: (notebookPath, name) => ipcRenderer.invoke(CH.sectionCreate, notebookPath, name),
  createPage: (sectionPath, title) => ipcRenderer.invoke(CH.pageCreate, sectionPath, title),

  readPage: (file) => ipcRenderer.invoke(CH.pageRead, file),
  writePage: (file: string, page: Page, expectedMtimeMs: number | null) =>
    ipcRenderer.invoke(CH.pageWrite, file, page, expectedMtimeMs),

  importAsset: (sectionPath, bytes, ext) =>
    ipcRenderer.invoke(CH.assetImport, sectionPath, bytes, ext),
  openAsset: (sectionPath, asset) => ipcRenderer.invoke(CH.assetOpen, sectionPath, asset),
  readAsset: (sectionPath, asset) => ipcRenderer.invoke(CH.assetRead, sectionPath, asset),
  notifyRecording: (active) => ipcRenderer.send(CH.recordingActive, active),

  renameEntry: (path, newName) => ipcRenderer.invoke(CH.entryRename, path, newName),
  movePage: (file, targetSectionPath) => ipcRenderer.invoke(CH.pageMove, file, targetSectionPath),
  trashEntry: (path) => ipcRenderer.invoke(CH.entryTrash, path),
  setColor: (path, color) => ipcRenderer.invoke(CH.entrySetColor, path, color),
  setOrder: (containerPath, order) => ipcRenderer.invoke(CH.orderSet, containerPath, order),
  search: (query) => ipcRenderer.invoke(CH.searchQuery, query),

  onVaultChange: (cb: (change: VaultChange) => void) => {
    const listener = (_e: unknown, change: VaultChange): void => cb(change)
    ipcRenderer.on(CH.vaultChanged, listener)
    return () => ipcRenderer.off(CH.vaultChanged, listener)
  },

  onDisplayRestore: (cb: () => void) => {
    const listener = (): void => cb()
    ipcRenderer.on(CH.displayRestore, listener)
    return () => ipcRenderer.off(CH.displayRestore, listener)
  }
}

contextBridge.exposeInMainWorld('notes', api)
