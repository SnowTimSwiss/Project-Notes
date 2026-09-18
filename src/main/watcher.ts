import { relative, sep } from 'node:path'
import { watch, type FSWatcher } from 'chokidar'
import type { BrowserWindow } from 'electron'
import { INK_SUFFIX, PAGE_SUFFIX, type VaultChange } from '../shared/types.js'
import { CH } from '../shared/ipc.js'

let watcher: FSWatcher | null = null

/** Eigene Schreibvorgänge kurz ausblenden, damit Autosave keinen Reload auslöst. */
const selfWrites = new Map<string, number>()
const SELF_WRITE_GRACE_MS = 2000

export function markSelfWrite(absPath: string): void {
  selfWrites.set(absPath, Date.now())
}

function isSelfWrite(absPath: string): boolean {
  const at = selfWrites.get(absPath)
  if (at == null) return false
  if (Date.now() - at > SELF_WRITE_GRACE_MS) {
    selfWrites.delete(absPath)
    return false
  }
  return true
}

export async function startWatching(root: string, win: BrowserWindow): Promise<void> {
  await watcher?.close()

  let treeTimer: NodeJS.Timeout | null = null
  const send = (change: VaultChange): void => {
    if (!win.isDestroyed()) win.webContents.send(CH.vaultChanged, change)
  }
  const scheduleTree = (): void => {
    if (treeTimer) clearTimeout(treeTimer)
    treeTimer = setTimeout(() => send({ kind: 'tree' }), 250)
  }

  watcher = watch(root, {
    ignoreInitial: true,
    // Der Transkriptions-Cache (<Seite>.ink.json) wird von der App selbst geschrieben und ist
    // kein Inhalt — sonst löste jede Handschrift-Erkennung einen Baum-Refresh aus.
    ignored: (path) => {
      const relPath = relative(root, path)
      return /(^|[\\/])\.|\.tmp-\d+/.test(relPath) || relPath.endsWith(INK_SUFFIX)
    },
    awaitWriteFinish: { stabilityThreshold: 400, pollInterval: 100 }
  })

  watcher
    .on('add', scheduleTree)
    .on('unlink', scheduleTree)
    .on('addDir', scheduleTree)
    .on('unlinkDir', scheduleTree)
    .on('change', (path) => {
      if (!path.endsWith(PAGE_SUFFIX) || isSelfWrite(path)) return
      send({ kind: 'page', file: relative(root, path).split(sep).join('/') })
    })
}

export async function stopWatching(): Promise<void> {
  await watcher?.close()
  watcher = null
}
