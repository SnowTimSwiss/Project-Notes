import type { SectionNode } from './types.js'

export interface FlatSection {
  section: SectionNode
  /** 0 = direkt im Notizbuch, 1 = in einer Gruppe darunter, … */
  depth: number
  /** Name mit den Gruppen darüber, z. B. „Analysis II / Woche 1“. */
  trail: string
}

/**
 * Abschnitte samt Unterabschnitten in Lesereihenfolge. Seit Abschnitte ineinander liegen dürfen,
 * braucht fast jede Stelle, die früher über `nb.sections` lief, diese flache Sicht — Suche,
 * Verknüpfungen, Zählungen. Wer die Verschachtelung zeichnen will, geht weiter über `sections`.
 */
export function flattenSections(sections: SectionNode[], parentTrail = '', depth = 0): FlatSection[] {
  const out: FlatSection[] = []
  for (const section of sections) {
    const trail = parentTrail ? `${parentTrail} / ${section.name}` : section.name
    out.push({ section, depth, trail })
    out.push(...flattenSections(section.sections, trail, depth + 1))
  }
  return out
}
