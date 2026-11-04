import type { Page, PageElement, Stroke } from './types.js'

/**
 * Die kleinste Änderungseinheit an einer Seite. Jede Op ist umkehrbar, daraus entsteht das Undo
 * im Renderer — und derselbe Satz Ops ist das, worauf der KI-Assistent seine Änderungen abbildet.
 *
 * Lag früher in store.ts. Seit der Hauptprozess Seiten ändert, die *nicht* offen sind, brauchen
 * beide Seiten dieselbe Implementierung: sonst driften die Regeln auseinander, je nachdem, ob
 * eine Seite gerade angezeigt wird oder nicht.
 */
export type Op =
  | { t: 'addStroke'; stroke: Stroke }
  | { t: 'delStroke'; stroke: Stroke }
  | { t: 'updStroke'; id: string; before: Partial<Stroke>; after: Partial<Stroke> }
  | { t: 'addEl'; el: PageElement }
  | { t: 'delEl'; el: PageElement }
  | { t: 'updEl'; id: string; before: Partial<PageElement>; after: Partial<PageElement> }

export function invert(op: Op): Op {
  switch (op.t) {
    case 'addStroke':
      return { t: 'delStroke', stroke: op.stroke }
    case 'delStroke':
      return { t: 'addStroke', stroke: op.stroke }
    case 'updStroke':
      return { t: 'updStroke', id: op.id, before: op.after, after: op.before }
    case 'addEl':
      return { t: 'delEl', el: op.el }
    case 'delEl':
      return { t: 'addEl', el: op.el }
    case 'updEl':
      return { t: 'updEl', id: op.id, before: op.after, after: op.before }
  }
}

export function applyOps(page: Page, ops: Op[]): Page {
  let elements = page.elements
  let strokes = page.strokes
  for (const op of ops) {
    switch (op.t) {
      case 'addStroke':
        strokes = [...strokes, op.stroke]
        break
      case 'delStroke':
        strokes = strokes.filter((s) => s.id !== op.stroke.id)
        break
      case 'updStroke':
        strokes = strokes.map((s) => (s.id === op.id ? { ...s, ...op.after } : s))
        break
      case 'addEl':
        elements = [...elements, op.el]
        break
      case 'delEl':
        elements = elements.filter((e) => e.id !== op.el.id)
        break
      case 'updEl':
        elements = elements.map((e) => (e.id === op.id ? ({ ...e, ...op.after } as PageElement) : e))
        break
    }
  }
  return { ...page, elements, strokes }
}
