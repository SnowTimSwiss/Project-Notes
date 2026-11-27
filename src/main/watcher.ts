import { relative, sep } from 'node:path'
import { watch, type FSWatcher } from 'chokidar'
import type { BrowserWindow } from 'electron'
import { INK_SUFFIX, PAGE_SUFFIX, type VaultChange } from '../shared/types.js'
import { CH } from '../shared/ipc.js'
import { STROKES_DIR, isInStrokesDir, pageForChunk } from './inkstore.js'

let watchers: FSWatcher[] = []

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

/**
 * Ein Beobachter je Speicherort. Die Ereignisse tragen den Vault-Pfad (mit Kennung), damit der
 * Renderer sie ohne Umrechnen zuordnen kann.
 */
export async function startWatching(
  targets: { id: string; root: string }[],
  win: BrowserWindow
): Promise<void> {
  await stopWatching()

  let treeTimer: NodeJS.Timeout | null = null
  const send = (change: VaultChange): void => {
    if (!win.isDestroyed()) win.webContents.send(CH.vaultChanged, change)
  }
  const scheduleTree = (): void => {
    if (treeTimer) clearTimeout(treeTimer)
    treeTimer = setTimeout(() => send({ kind: 'tree' }), 250)
  }

  for (const { id, root } of targets) {
    const toVaultPath = (absPath: string): string =>
      [id, ...relative(root, absPath).split(sep)].join('/')

    const instance = watch(root, {
      ignoreInitial: true,
      // Der Transkriptions-Cache (<Seite>.ink.json) wird von der App selbst geschrieben und ist
      // kein Inhalt — sonst löste jede Handschrift-Erkennung einen Baum-Refresh aus.
      // Versteckte Ordner bleiben aussen vor — bis auf die Strich-Häppchen (.strokes), deren
      // Änderungen von einem anderen Gerät die offene Seite neu laden sollen.
      ignored: (path) => {
        const relPath = relative(root, path)
        if (/\.tmp-\d+/.test(relPath) || relPath.endsWith(INK_SUFFIX)) return true
        return relPath.split(/[\\/]/).some((seg) => seg.startsWith('.') && seg !== STROKES_DIR)
      },
      awaitWriteFinish: { stabilityThreshold: 400, pollInterval: 100 }
    })

    // Ein Häppchen gehört zu einer Seite, nicht zum Baum: Änderung → diese Seite neu laden.
    const onChunk = (path: string): boolean => {
      if (!isInStrokesDir(path)) return false
      const page = pageForChunk(path)
      if (page && !isSelfWrite(path)) send({ kind: 'page', file: toVaultPath(page) })
      return true
    }
    const tree = (path: string): void => {
      if (!onChunk(path)) scheduleTree()
    }

    instance
      .on('add', tree)
      .on('unlink', tree)
      .on('addDir', tree)
      .on('unlinkDir', tree)
      // Ein Speicherort, der während der Beobachtung verschwindet, soll den Baum nicht stören.
      .on('error', scheduleTree)
      .on('change', (path) => {
        if (onChunk(path)) return
        if (!path.endsWith(PAGE_SUFFIX) || isSelfWrite(path)) return
        send({ kind: 'page', file: toVaultPath(path) })
      })
    watchers.push(instance)
  }
}

export async function stopWatching(): Promise<void> {
  const closing = watchers.splice(0)
  await Promise.all(closing.map((w) => w.close()))
}
