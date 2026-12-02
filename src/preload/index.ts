import { contextBridge, ipcRenderer } from 'electron'
import { CH } from '../shared/ipc.js'
import type {
  UpdateStatus,
  AiEvent,
  AiInvokeRequest,
  AiSettings,
  AskContext,
  Page,
  PlatformApi,
  VaultChange
} from '../shared/types.js'

const api: PlatformApi = {
  readTree: () => ipcRenderer.invoke(CH.treeRead),
  addSpace: () => ipcRenderer.invoke(CH.spaceAdd),
  renameSpace: (id, name) => ipcRenderer.invoke(CH.spaceRename, id, name),
  removeSpace: (id) => ipcRenderer.invoke(CH.spaceRemove, id),

  createNotebook: (name, spaceId) => ipcRenderer.invoke(CH.notebookCreate, name, spaceId),
  createSection: (notebookPath, name) => ipcRenderer.invoke(CH.sectionCreate, notebookPath, name),
  createPage: (sectionPath, title) => ipcRenderer.invoke(CH.pageCreate, sectionPath, title),

  readPage: (file) => ipcRenderer.invoke(CH.pageRead, file),
  writePageDelta: (file, delta, expectedMtimeMs) =>
    ipcRenderer.invoke(CH.pageWriteDelta, file, delta, expectedMtimeMs),
  writePage: (file: string, page: Page, expectedMtimeMs: number | null) =>
    ipcRenderer.invoke(CH.pageWrite, file, page, expectedMtimeMs),

  importAsset: (sectionPath, bytes, ext) =>
    ipcRenderer.invoke(CH.assetImport, sectionPath, bytes, ext),
  openAsset: (sectionPath, asset) => ipcRenderer.invoke(CH.assetOpen, sectionPath, asset),
  readAsset: (sectionPath, asset) => ipcRenderer.invoke(CH.assetRead, sectionPath, asset),
  assetSize: (sectionPath, asset) => ipcRenderer.invoke(CH.assetSize, sectionPath, asset),
  readAssetRange: (sectionPath, asset, start, end) =>
    ipcRenderer.invoke(CH.assetReadRange, sectionPath, asset, start, end),
  notifyRecording: (active) => ipcRenderer.send(CH.recordingActive, active),

  renameEntry: (path, newName) => ipcRenderer.invoke(CH.entryRename, path, newName),
  movePage: (file, targetSectionPath) => ipcRenderer.invoke(CH.pageMove, file, targetSectionPath),
  moveNotebook: (path, spaceId) => ipcRenderer.invoke(CH.notebookMove, path, spaceId),
  exportNotebook: (path) => ipcRenderer.invoke(CH.notebookExport, path),
  importNotebook: (spaceId) => ipcRenderer.invoke(CH.notebookImport, spaceId),
  savePdf: (name, images) => ipcRenderer.invoke(CH.pdfSave, name, images),
  onNotice: (cb: (text: string) => void) => {
    const listener = (_e: unknown, text: string): void => cb(text)
    ipcRenderer.on(CH.appNotice, listener)
    return () => ipcRenderer.off(CH.appNotice, listener)
  },
  onUpdateStatus: (cb: (status: UpdateStatus) => void) => {
    const listener = (_e: unknown, status: UpdateStatus): void => cb(status)
    ipcRenderer.on(CH.updateStatus, listener)
    return () => ipcRenderer.off(CH.updateStatus, listener)
  },
  installUpdate: () => ipcRenderer.invoke(CH.updateInstall),
  restartApp: () => ipcRenderer.invoke(CH.updateRestart),
  openUpdate: () => ipcRenderer.invoke(CH.updateOpen),
  trashEntry: (path) => ipcRenderer.invoke(CH.entryTrash, path),
  setColor: (path, color) => ipcRenderer.invoke(CH.entrySetColor, path, color),
  setOrder: (containerPath, order) => ipcRenderer.invoke(CH.orderSet, containerPath, order),
  search: (query) => ipcRenderer.invoke(CH.searchQuery, query),
  listTags: () => ipcRenderer.invoke(CH.tagsList),
  setTag: (file, elId, index, tag) => ipcRenderer.invoke(CH.tagSet, file, elId, index, tag),

  onVaultChange: (cb: (change: VaultChange) => void) => {
    const listener = (_e: unknown, change: VaultChange): void => cb(change)
    ipcRenderer.on(CH.vaultChanged, listener)
    return () => ipcRenderer.off(CH.vaultChanged, listener)
  },

  onDisplayRestore: (cb: () => void) => {
    const listener = (): void => cb()
    ipcRenderer.on(CH.displayRestore, listener)
    return () => ipcRenderer.off(CH.displayRestore, listener)
  },

  aiAsk: (prompt: string, context: AskContext) => ipcRenderer.invoke(CH.aiAsk, prompt, context),
  aiCancel: () => ipcRenderer.send(CH.aiCancel),
  aiReset: () => ipcRenderer.send(CH.aiReset),
  aiUndo: () => ipcRenderer.invoke(CH.aiUndo),

  onAiEvent: (cb: (event: AiEvent) => void) => {
    const listener = (_e: unknown, event: AiEvent): void => cb(event)
    ipcRenderer.on(CH.aiEvent, listener)
    return () => ipcRenderer.off(CH.aiEvent, listener)
  },

  // Gegenrichtung: der Hauptprozess fragt, der Renderer antwortet unter derselben Nummer. Die
  // Antwort geht immer raus — auch im Fehlerfall, sonst wartet der Agent bis zum Zeitablauf.
  onAiInvoke: (handler: (kind: string, payload: Record<string, unknown>) => Promise<unknown>) => {
    const listener = (_e: unknown, req: AiInvokeRequest): void => {
      handler(req.kind, req.payload).then(
        (value) => ipcRenderer.send(CH.aiInvokeResult, { id: req.id, ok: true, value }),
        (err: unknown) =>
          ipcRenderer.send(CH.aiInvokeResult, {
            id: req.id,
            ok: false,
            error: err instanceof Error ? err.message : String(err)
          })
      )
    }
    ipcRenderer.on(CH.aiInvoke, listener)
    return () => ipcRenderer.off(CH.aiInvoke, listener)
  },

  aiGetSettings: () => ipcRenderer.invoke(CH.aiSettingsGet),
  aiSetSettings: (next: AiSettings) => ipcRenderer.invoke(CH.aiSettingsSet, next),
  aiSetActive: (id: string) => ipcRenderer.invoke(CH.aiActiveSet, id),
  aiListModels: (profileId?: string) => ipcRenderer.invoke(CH.aiModels, profileId),
  aiProbe: (profileId: string) => ipcRenderer.invoke(CH.aiProbe, profileId)
}

contextBridge.exposeInMainWorld('notes', api)
