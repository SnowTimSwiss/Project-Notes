import type { Stroke } from './types.js'

/**
 * Handgeschriebenes liegt im Modell als lose Striche vor — für eine KI (und für einen Cache der
 * Transkription) braucht es Blöcke: eine Zeile Text, eine Skizze, eine Randnotiz. Gruppiert wird
 * rein geometrisch über die `bbox`, die ohnehin an jedem Strich hängt; es gibt keine Zeit- oder
 * Reihenfolgeinformation im Modell, auf die man sich sonst stützen könnte.
 */

export type Bbox = [number, number, number, number]

export interface InkBlock {
  /** Kurzes, aus der Lesereihenfolge abgeleitetes Kürzel: ink1, ink2 … */
  handle: string
  strokeIds: string[]
  bbox: Bbox
  /** Über die beteiligten Striche gebildet — ändert sich die Tinte, ändert sich der Hash. */
  hash: string
}

/**
 * Wie weit zwei Striche auseinanderliegen dürfen und trotzdem zum selben Block zählen. Waagrecht
 * grosszügiger als senkrecht: Wortabstände innerhalb einer Zeile sind breiter als der Abstand
 * zwischen zwei Zeilen hoch ist, und zwei untereinanderliegende Zeilen sollen getrennt bleiben.
 */
const PAD_X = 42
const PAD_Y = 12

function inflated(s: Stroke): Bbox {
  const [x0, y0, x1, y1] = s.bbox
  const pad = s.size / 2
  return [x0 - pad - PAD_X, y0 - pad - PAD_Y, x1 + pad + PAD_X, y1 + pad + PAD_Y]
}

function overlaps(a: Bbox, b: Bbox): boolean {
  return !(a[2] < b[0] || b[2] < a[0] || a[3] < b[1] || b[3] < a[1])
}

function union(a: Bbox, b: Bbox): Bbox {
  return [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])]
}

/**
 * FNV-1a. Bewusst kein node:crypto — dieselbe Funktion läuft im Renderer und im Hauptprozess,
 * und für „hat sich die Tinte seit der letzten Transkription geändert?" reichen 32 Bit.
 */
export function hashOf(parts: string[]): string {
  let h = 0x811c9dc5
  for (const part of parts) {
    for (let i = 0; i < part.length; i++) {
      h ^= part.charCodeAt(i)
      h = Math.imul(h, 0x01000193)
    }
  }
  return (h >>> 0).toString(16).padStart(8, '0')
}

/**
 * Fasst Striche zu Blöcken zusammen. Zwei Striche landen im selben Block, wenn sich ihre um
 * PAD_X/PAD_Y aufgeblähten Kästen berühren — transitiv, also verbindet ein Strich in der Mitte
 * auch zwei, die sich selbst nicht berühren (genau richtig für ein durchgezogenes Wort).
 *
 * Die Blöcke kommen in Lesereihenfolge zurück (oben nach unten, dann links nach rechts); daraus
 * ergeben sich die stabilen Kürzel ink1, ink2 … Solange sich die Tinte nicht ändert, bleibt die
 * Zuordnung über Sitzungen hinweg gleich, ohne dass irgendwo eine ID gespeichert werden müsste.
 */
export function groupInk(strokes: Stroke[]): InkBlock[] {
  if (!strokes.length) return []

  // Nach linker Kante sortiert durchgehen und nur gegen noch „offene" Blöcke prüfen, deren
  // rechte Kante noch nicht überschritten ist — sonst wäre das quadratisch in der Strichzahl.
  const order = strokes
    .map((s, i) => ({ s, i, box: inflated(s) }))
    .sort((a, b) => a.box[0] - b.box[0])

  const closed: { box: Bbox; members: number[] }[] = []
  let groups: { box: Bbox; members: number[] }[] = []

  for (const { i, box } of order) {
    // Alles, dessen rechte Kante links des aktuellen Strichs liegt, kann von ihm und von allen
    // folgenden (die noch weiter rechts anfangen) nicht mehr berührt werden.
    const stillOpen: typeof groups = []
    for (const g of groups) {
      if (g.box[2] < box[0]) closed.push(g)
      else stillOpen.push(g)
    }
    groups = stillOpen

    const touching: number[] = []
    for (let g = 0; g < groups.length; g++) {
      if (overlaps(groups[g].box, box)) touching.push(g)
    }
    if (!touching.length) {
      groups.push({ box, members: [i] })
      continue
    }
    // Berührt der Strich mehrere Blöcke, schliesst er sie zusammen.
    const target = groups[touching[0]]
    target.box = union(target.box, box)
    target.members.push(i)
    for (let k = touching.length - 1; k >= 1; k--) {
      const merged = groups.splice(touching[k], 1)[0]
      target.box = union(target.box, merged.box)
      target.members.push(...merged.members)
    }
  }

  const blocks = [...closed, ...groups].map((g) => {
    const members = g.members.map((i) => strokes[i])
    let bbox: Bbox = [...members[0].bbox]
    for (const s of members.slice(1)) bbox = union(bbox, s.bbox)
    return {
      strokeIds: members.map((s) => s.id),
      bbox,
      // Punktzahl statt Punkte: ein nachgezogener Strich ändert sie, ein reines Verschieben der
      // Seite nicht — und der Hash bleibt kurz.
      hash: hashOf(members.map((s) => `${s.id}:${s.points.length}`).sort())
    }
  })

  blocks.sort((a, b) => a.bbox[1] - b.bbox[1] || a.bbox[0] - b.bbox[0])
  return blocks.map((b, i) => ({ handle: `ink${i + 1}`, ...b }))
}
