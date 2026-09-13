import type { VaultTree } from '@shared/types.js'
import { PAGE_SUFFIX } from '@shared/types.js'
import { flattenSections } from '@shared/tree.js'
import { useStore } from '../store.js'

export type NoteTargetKind = 'page' | 'section' | 'notebook'

export interface NoteTarget {
  kind: NoteTargetKind
  /** Vault-relativer Pfad: Seiten mit .page.json, Abschnitte/Notizbücher der Ordner. */
  path: string
  /** Was im Text steht: der Name des Ziels. */
  name: string
  /** Voller Pfad in Klartext, z. B. „Studium / Analysis II / Vorlesung 12“. */
  trail: string
}

/**
 * Verknüpfungen sind eigene URLs, damit sie durch denselben HTML-Filter passen wie alles andere
 * und in der gespeicherten Datei lesbar bleiben: note://page/Studium/Analysis%20II/…
 */
export function noteHref(kind: NoteTargetKind, path: string): string {
  return `note://${kind}/${path.split('/').map(encodeURIComponent).join('/')}`
}

export function parseNoteHref(href: string): { kind: NoteTargetKind; path: string } | null {
  const match = /^note:\/\/(page|section|notebook)\/(.+)$/i.exec(href)
  if (!match) return null
  return {
    kind: match[1].toLowerCase() as NoteTargetKind,
    path: match[2].split('/').map(decodeURIComponent).join('/')
  }
}

/** Alle verknüpfbaren Ziele des Vaults, flach und mit sprechendem Pfad für die Suche. */
export function linkTargets(tree: VaultTree | null): NoteTarget[] {
  if (!tree) return []
  const out: NoteTarget[] = []
  for (const nb of tree.notebooks) {
    out.push({ kind: 'notebook', path: nb.path, name: nb.name, trail: nb.name })
    for (const { section: sec, trail } of flattenSections(nb.sections, nb.name)) {
      out.push({ kind: 'section', path: sec.path, name: sec.name, trail })
      for (const p of sec.pages) {
        out.push({ kind: 'page', path: p.file, name: p.title, trail: `${trail} / ${p.title}` })
      }
    }
  }
  return out
}

/**
 * Sucht wie der getippte Pfad aussieht: „schule/math/test1“ trifft, wenn die Teile der Reihe
 * nach im Pfad vorkommen. Leerzeichen trennen wie Schrägstriche, damit beides funktioniert.
 */
export function matchTargets(targets: NoteTarget[], query: string): NoteTarget[] {
  const parts = query
    .toLowerCase()
    .split(/[/\s]+/)
    .filter(Boolean)
  const scored: { target: NoteTarget; score: number }[] = []

  for (const target of targets) {
    const hay = target.trail.toLowerCase()
    let from = 0
    let ok = true
    for (const part of parts) {
      const at = hay.indexOf(part, from)
      if (at < 0) {
        ok = false
        break
      }
      from = at + part.length
    }
    if (!ok) continue
    // Seiten zuerst, dann Abschnitte, dann Notizbücher; innerhalb davon kürzere Pfade zuerst.
    const kindRank = target.kind === 'page' ? 0 : target.kind === 'section' ? 1 : 2
    scored.push({ target, score: kindRank * 1000 + hay.length })
  }
  return scored.sort((a, b) => a.score - b.score).map((s) => s.target)
}

/** Öffnet das Ziel einer Verknüpfung; meldet sich, wenn es inzwischen weg ist. */
export async function followNoteLink(href: string): Promise<void> {
  const target = parseNoteHref(href)
  if (!target) return
  const state = useStore.getState()

  if (target.kind === 'page') {
    try {
      await state.openPage(target.path)
    } catch {
      state.setNotice(`Die verknüpfte Seite „${target.path.replace(PAGE_SUFFIX, '')}“ gibt es nicht mehr.`)
    }
    return
  }

  // Notizbuch ist immer das erste Pfadsegment — bei einem Notizbuch-Ziel ist path selbst schon
  // nur dieses eine Segment, bei einem (beliebig tief verschachtelten) Abschnitt der Anfang davon.
  state.setActiveNotebook(target.path.split('/')[0])
  if (target.kind === 'section') state.setActiveSection(target.path)
}
