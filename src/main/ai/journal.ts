import { basename, dirname } from 'node:path'
import { applyOps, invert, type Op } from '../../shared/ops.js'
import * as vault from '../vault.js'
import type { ToolContext } from './tools.js'

/**
 * Ein Fahrtenbuch über alles, was der Assistent verändert hat — und der Weg zurück.
 *
 * Nötig, weil das Undo der App am geöffneten Dokument hängt: eine Änderung an einer *anderen*
 * Seite, eine neu angelegte Seite, ein Umbenennen — das alles kennt Strg+Z nicht. Hier wird
 * deshalb jeder Eingriff mit seiner Umkehrung notiert, gebündelt pro Antwort. „Zurücknehmen"
 * setzt damit genau das zurück, was auf die letzte Frage hin passiert ist, und nichts anderes.
 */

export type Change =
  | { kind: 'ops'; file: string; ops: Op[]; label: string }
  | { kind: 'created'; path: string; label: string }
  | { kind: 'renamed'; from: string; to: string; label: string }
  | { kind: 'moved'; fromSection: string; to: string; label: string }
  | { kind: 'trashed'; trashed: string; original: string; label: string }

/** Wie viele Antworten weit man zurückgehen kann. */
const MAX_TURNS = 20

const turns: { changes: Change[] }[] = []
let current: { changes: Change[] } | null = null

/** Beginnt die Buchung für eine Antwort. */
export function beginTurn(): void {
  current = { changes: [] }
}

/** Schliesst sie ab und meldet, wie viel dabei herausgekommen ist. */
export function endTurn(): number {
  const count = current?.changes.length ?? 0
  if (current?.changes.length) {
    turns.push(current)
    while (turns.length > MAX_TURNS) turns.shift()
  }
  current = null
  return count
}

export function record(change: Change): void {
  current?.changes.push(change)
}

export function canUndo(): boolean {
  return turns.length > 0
}

/** Verwirft das Fahrtenbuch — beim „Neuer Chat" gibt es nichts mehr zurückzunehmen. */
export function clearJournal(): void {
  turns.length = 0
  current = null
}

/** Die Umkehrung einer Op-Liste: rückwärts, und jede einzelne gespiegelt. */
async function revertOps(file: string, ops: Op[], ctx: ToolContext): Promise<void> {
  const back = [...ops].reverse().map(invert)
  // Ist die Seite offen, muss es durch den Store — sonst zeigte das Fenster weiter den Stand von
  // vorhin. Ist sie es nicht, geht es direkt auf die Platte.
  const applied = await ctx.invokeRenderer<boolean>('editOpenPage', { file, ops: back, undo: true })
  if (applied) return
  const loaded = await vault.readPage(file)
  await vault.writePage(file, applyOps(loaded.page, back), loaded.mtimeMs)
}

/**
 * Nimmt die letzte Antwort zurück. Läuft rückwärts durch ihre Einträge, damit sich Schritte, die
 * aufeinander aufbauen (Seite anlegen → beschreiben), sauber abwickeln.
 */
export async function undoLastTurn(ctx: ToolContext): Promise<string[]> {
  const turn = turns.pop()
  if (!turn) return []

  const notes: string[] = []
  for (const change of [...turn.changes].reverse()) {
    try {
      switch (change.kind) {
        case 'ops':
          await revertOps(change.file, change.ops, ctx)
          notes.push(`${change.label} zurückgenommen`)
          break
        case 'created': {
          const where = await vault.trashEntry(change.path)
          notes.push(`${change.label} entfernt (liegt im Papierkorb: ${where})`)
          break
        }
        case 'renamed': {
          const back = basename(change.from).replace(/\.page\.json$/, '')
          await vault.renameEntry(change.to, back)
          notes.push(`Name „${back}" wiederhergestellt`)
          break
        }
        case 'moved':
          await vault.movePage(change.to, change.fromSection)
          notes.push(`zurück nach ${change.fromSection} verschoben`)
          break
        case 'trashed': {
          const back = await vault.restoreEntry(change.trashed, change.original)
          notes.push(`aus dem Papierkorb geholt: ${back}`)
          break
        }
      }
    } catch (err) {
      // Einen Schritt, der sich nicht mehr umkehren lässt (Datei von Hand verschoben), nicht
      // den ganzen Rückweg abbrechen lassen — der Rest ist trotzdem zurücknehmbar.
      notes.push(
        `NICHT zurückgenommen: ${change.label} (${err instanceof Error ? err.message : String(err)})`
      )
    }
  }
  return notes
}

/** Hilfe für move_page: der Abschnitt, aus dem eine Datei kommt. */
export function sectionOfFile(file: string): string {
  return dirname(file).split(/[\\/]/).join('/')
}
