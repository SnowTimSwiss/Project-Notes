import type { TagId } from '@shared/tags.js'
import { selectionInBody } from './richtext.js'

/**
 * Tags setzen und umschalten. Ein Tag hängt an einer *Zeile*; im Textblock sind Zeilen aber mal
 * <div>, mal <li>, mal nackter Text direkt im Block (so legt Chromium die erste Zeile an). Darum
 * wird erst jeder lose Text in ein <div> gewickelt, dann wird auf den Zeilen gearbeitet.
 */

const BLOCK = new Set(['DIV', 'P', 'H1', 'H2', 'H3', 'UL', 'OL', 'LI', 'BLOCKQUOTE', 'PRE'])

const isBlock = (n: Node): n is HTMLElement => n.nodeType === Node.ELEMENT_NODE && BLOCK.has((n as Element).tagName)

const hasBlockChild = (el: Element): boolean => [...el.children].some((c) => BLOCK.has(c.tagName))

/** Wickelt lose Textstücke (samt abschliessendem <br>) in <div>-Zeilen — überall dort, wo Blöcke wohnen. */
export function normalizeLines(container: HTMLElement): void {
  let run: Node[] = []
  const flush = (): void => {
    if (!run.length) return
    const meaningful = run.some(
      (n) => n.nodeType === Node.ELEMENT_NODE || (n.textContent ?? '').trim().length > 0
    )
    if (meaningful) {
      const line = document.createElement('div')
      container.insertBefore(line, run[0])
      for (const n of run) line.appendChild(n)
    }
    run = []
  }

  for (const node of [...container.childNodes]) {
    if (isBlock(node)) {
      flush()
      if ((node.tagName === 'DIV' || node.tagName === 'BLOCKQUOTE') && hasBlockChild(node)) normalizeLines(node)
    } else {
      run.push(node)
      if (node.nodeName === 'BR') flush()
    }
  }
  flush()
}

/** Alle Zeilen unterhalb von `container` (Listenpunkte statt Listen, Einzüge aufgelöst). */
export function lineBlocks(container: HTMLElement): HTMLElement[] {
  const out: HTMLElement[] = []
  for (const child of [...container.children] as HTMLElement[]) {
    if (!BLOCK.has(child.tagName)) continue
    if (child.tagName === 'UL' || child.tagName === 'OL') {
      for (const li of [...child.children] as HTMLElement[]) if (li.tagName === 'LI') out.push(li)
    } else if ((child.tagName === 'DIV' || child.tagName === 'BLOCKQUOTE') && hasBlockChild(child)) {
      out.push(...lineBlocks(child))
    } else {
      out.push(child)
    }
  }
  return out
}

/** Zeilen, die die Auswahl berührt. Ein leerer Block bekommt eine erste Zeile. */
export function selectedLines(body: HTMLElement, range: Range): HTMLElement[] {
  const keep = {
    sc: range.startContainer,
    so: range.startOffset,
    ec: range.endContainer,
    eo: range.endOffset
  }
  normalizeLines(body)
  // Das Umhängen zerlegt lebende Bereiche — danach auf dieselben Knoten zurücksetzen.
  try {
    range.setStart(keep.sc, keep.so)
    range.setEnd(keep.ec, keep.eo)
  } catch {
    /* Knoten weg: dann gilt die Auswahl unten als leer. */
  }

  let lines = lineBlocks(body).filter((b) => range.intersectsNode(b))
  if (!lines.length && !body.textContent?.trim()) {
    body.innerHTML = '<div><br></div>'
    lines = lineBlocks(body)
    range.setStart(lines[0], 0)
    range.collapse(true)
  }
  const sel = window.getSelection()
  sel?.removeAllRanges()
  sel?.addRange(range)
  return lines
}

const isTodo = (t: string | null): boolean => t === 'todo' || t === 'done'

/** Setzt `tag` auf alle ausgewählten Zeilen — oder nimmt es wieder weg, wenn alle es schon tragen. */
export function applyTag(tag: TagId): boolean {
  const target = selectionInBody()
  if (!target) return false
  const lines = selectedLines(target.body, target.range)
  if (!lines.length) return false

  const same = (t: string | null): boolean => (tag === 'todo' ? isTodo(t) : t === tag)
  const remove = lines.every((l) => same(l.getAttribute('data-tag')))
  for (const line of lines) {
    if (remove) line.removeAttribute('data-tag')
    // Eine schon erledigte Aufgabe bleibt erledigt, wenn man „Aufgabe“ erneut anwendet.
    else if (!(tag === 'todo' && line.getAttribute('data-tag') === 'done')) line.setAttribute('data-tag', tag)
  }
  // Mutationen über DOM zählen nicht als Eingabe — der Textblock soll sie trotzdem speichern.
  target.body.dispatchEvent(new Event('input', { bubbles: true }))
  return true
}

/** Welche Tags trägt die Zeile an der Schreibmarke? Für die Hervorhebung im Menüband. */
export function tagsAtCaret(): Set<string> {
  const sel = window.getSelection()
  const out = new Set<string>()
  if (!sel?.rangeCount) return out
  const start = sel.getRangeAt(0).startContainer
  const el = start instanceof Element ? start : start.parentElement
  const line = el?.closest('[data-tag]')
  const body = el?.closest('.text-block-body')
  if (line && body?.contains(line)) out.add(line.getAttribute('data-tag') ?? '')
  return out
}

/** Aufgabe ↔ erledigt. Gibt zurück, ob die Zeile eine Aufgabe war. */
export function toggleTodo(line: HTMLElement): boolean {
  const tag = line.getAttribute('data-tag')
  if (!isTodo(tag)) return false
  line.setAttribute('data-tag', tag === 'todo' ? 'done' : 'todo')
  return true
}

/**
 * Enter auf einer *leeren* getaggten Zeile beendet die Reihe: das Tag fällt weg statt sich auf
 * eine weitere leere Zeile zu vererben. Liefert true, wenn die Taste damit verbraucht ist.
 */
export function endTagRun(body: HTMLElement, e: React.KeyboardEvent): boolean {
  const sel = window.getSelection()
  if (!sel?.rangeCount) return false
  const start = sel.getRangeAt(0).startContainer
  const el = start instanceof Element ? start : start.parentElement
  const line = el?.closest<HTMLElement>('[data-tag]')
  if (!line || !body.contains(line) || line.textContent?.trim()) return false
  e.preventDefault()
  line.removeAttribute('data-tag')
  body.dispatchEvent(new Event('input', { bubbles: true }))
  return true
}

/**
 * Nach einem Zeilenumbruch erbt die neue Zeile das Tag (wie bei OneNote) — eine erledigte
 * Aufgabe wird für die neue Zeile aber wieder offen.
 */
export function reopenAfterParagraph(body: HTMLElement): void {
  const anchor = window.getSelection()?.anchorNode
  const el = anchor instanceof Element ? anchor : anchor?.parentElement
  const line = el?.closest<HTMLElement>('[data-tag="done"]')
  if (line && body.contains(line)) line.setAttribute('data-tag', 'todo')
}
