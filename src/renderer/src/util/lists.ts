import { selectionInBody } from './richtext.js'
import { selectedLines } from './tags.js'

/** Ein Einzugsschritt in Pixeln — passt zur 28px-Zeilenhöhe des Rasters. */
const STEP = 28
const MAX_LEVEL = 8

const inList = (el: HTMLElement): boolean => el.tagName === 'LI'

function fireInput(body: HTMLElement): void {
  // Mutationen über DOM zählen nicht als Eingabe — der Textblock soll sie trotzdem speichern.
  body.dispatchEvent(new Event('input', { bubbles: true }))
}

const isList = (n: Element | null | undefined): n is HTMLElement => !!n && (n.tagName === 'UL' || n.tagName === 'OL')

/** Listenpunkte, die die Auswahl berührt — nur die obersten (ein Unterpunkt wandert mit seinem Punkt mit). */
function selectedItems(body: HTMLElement, range: Range): HTMLLIElement[] {
  const at = (node: Node): HTMLLIElement | null => {
    const el = node instanceof Element ? node : node.parentElement
    const li = el?.closest('li')
    return li && body.contains(li) ? li : null
  }
  if (range.collapsed) {
    const li = at(range.startContainer)
    return li ? [li] : []
  }
  const hits = [...body.querySelectorAll('li')].filter((li) => range.intersectsNode(li))
  return hits.filter((li) => !hits.some((other) => other !== li && other.contains(li)))
}

/**
 * Einen Listenpunkt eine Ebene tiefer: er wird Unterpunkt seines Vorgängers. Der erste Punkt einer
 * Liste hat keinen Vorgänger und bleibt, wo er ist (wie in Word).
 */
function indentItem(li: HTMLLIElement): boolean {
  const list = li.parentElement
  const prev = li.previousElementSibling
  if (!isList(list) || !prev) return false
  // Alte, vom Browser gebaute Verschachtelung (<ul> direkt in <ul>): dort hinein.
  if (isList(prev)) {
    prev.appendChild(li)
    return true
  }
  if (prev.tagName !== 'LI') return false
  let sub = prev.lastElementChild
  if (!isList(sub)) {
    sub = document.createElement(list.tagName.toLowerCase())
    prev.appendChild(sub)
  }
  sub.appendChild(li)
  return true
}

/**
 * Einen Listenpunkt eine Ebene höher. Auf der obersten Ebene wird er wieder zur normalen Zeile.
 * Nachfolgende Punkte derselben Liste werden zu seinen Unterpunkten, damit die Reihenfolge bleibt.
 */
function outdentItem(li: HTMLLIElement): HTMLElement | null {
  const list = li.parentElement
  if (!isList(list)) return null
  const container = list.parentElement
  if (!container) return null

  const following: Element[] = []
  for (let n = li.nextElementSibling; n; n = n.nextElementSibling) following.push(n)
  if (following.length) {
    let sub = li.lastElementChild
    if (!isList(sub) || sub.tagName !== list.tagName) {
      sub = document.createElement(list.tagName.toLowerCase())
      li.appendChild(sub)
    }
    for (const n of following) sub.appendChild(n)
  }

  let result: HTMLElement = li
  if (container.tagName === 'LI') {
    container.after(li)
  } else if (isList(container)) {
    list.after(li)
  } else {
    // Oberste Ebene: aus dem Punkt wird eine gewöhnliche Zeile, seine Unterliste folgt ihr.
    const line = document.createElement('div')
    const tag = li.getAttribute('data-tag')
    if (tag) line.setAttribute('data-tag', tag)
    const nested: Element[] = []
    for (const child of [...li.childNodes]) {
      if (child instanceof Element && isList(child)) nested.push(child)
      else line.appendChild(child)
    }
    if (!line.firstChild) line.appendChild(document.createElement('br'))
    list.after(line, ...nested)
    li.remove()
    result = line
  }
  if (!list.children.length) list.remove()
  return result
}

/** Führt eine DOM-Umstellung aus und setzt die Auswahl danach auf dieselben Stellen zurück. */
function keepingSelection(range: Range, work: () => boolean): boolean {
  const keep = [range.startContainer, range.startOffset, range.endContainer, range.endOffset] as const
  const changed = work()
  const sel = window.getSelection()
  try {
    const next = document.createRange()
    next.setStart(keep[0], keep[1])
    next.setEnd(keep[2], keep[3])
    sel?.removeAllRanges()
    sel?.addRange(next)
  } catch {
    /* Knoten weg — dann bleibt die Auswahl, wo der Browser sie hingesetzt hat. */
  }
  return changed
}

/**
 * Einrücken (+1) und Ausrücken (-1) für Tab, Umschalt+Tab und die Menüband-Knöpfe.
 *
 * Listen stellen wir selbst um statt per execCommand('indent'/'outdent'): Chromium baut dabei
 * <ul> direkt in <ul> und kommt aus dieser Verschachtelung selbst nicht mehr heraus —
 * Umschalt+Tab tat einfach nichts. Normale Zeilen bekommen einen margin-left in festen Schritten
 * (früher verschachtelte Blockquotes, die sich ebenfalls nicht zurücknehmen liessen).
 */
export function indentSelection(direction: 1 | -1): boolean {
  const target = selectionInBody()
  if (!target) return false
  const { body, range } = target

  const items = selectedItems(body, range)
  if (items.length) {
    const changed = keepingSelection(range, () => {
      let any = false
      // Beim Ausrücken von unten nach oben, damit „nachfolgende Punkte“ nicht doppelt wandern.
      for (const li of direction === 1 ? items : [...items].reverse()) {
        any = (direction === 1 ? indentItem(li) : outdentItem(li) !== null) || any
      }
      return any
    })
    if (changed) fireInput(body)
    return true
  }

  const lines = selectedLines(body, range)
  if (!lines.length) return false
  for (const line of lines) {
    if (inList(line)) continue
    const current = parseInt(line.style.marginLeft || '0', 10) || 0
    // Alte Einzüge aus execCommand('indent') hängen an einem Blockquote darum herum.
    if (direction === -1 && current === 0 && line.closest('blockquote') && body.contains(line)) {
      document.execCommand('outdent')
      continue
    }
    const level = Math.max(0, Math.min(MAX_LEVEL, Math.round(current / STEP) + direction))
    if (level === 0) line.style.removeProperty('margin-left')
    else line.style.marginLeft = `${level * STEP}px`
    if (!line.getAttribute('style')) line.removeAttribute('style')
  }
  fireInput(body)
  return true
}

/**
 * Enter auf einem leeren Listenpunkt rückt ihn aus — auf der obersten Ebene endet damit die Liste
 * (wie in Word und OneNote). Liefert true, wenn die Taste damit verbraucht ist.
 */
export function exitEmptyListItem(body: HTMLElement, e: React.KeyboardEvent): boolean {
  const sel = window.getSelection()
  if (!sel?.rangeCount || !sel.getRangeAt(0).collapsed) return false
  const range = sel.getRangeAt(0)
  const node = range.startContainer
  const li = (node instanceof Element ? node : node.parentElement)?.closest('li')
  if (!li || !body.contains(li)) return false
  // Nur der eigene Text zählt, nicht der von Unterpunkten.
  const own = [...li.childNodes].filter((n) => !(n instanceof Element && isList(n)))
  if (own.some((n) => (n.textContent ?? '').trim())) return false
  e.preventDefault()
  const target = outdentItem(li)
  if (target) {
    // Schreibmarke an den Anfang der Zeile an ihrem neuen Ort.
    const caret = document.createRange()
    caret.setStart(target, 0)
    caret.collapse(true)
    sel.removeAllRanges()
    sel.addRange(caret)
  }
  fireInput(body)
  return true
}

const BULLET = /^[-*•][\s ]$/
const NUMBER = /^\d{1,3}[.)][\s ]$/

/**
 * „- “ oder „* “ am Zeilenanfang wird zur Aufzählung, „1. “ zur Nummerierung — wie in Word und
 * OneNote. Gerufen nach jedem getippten Leerzeichen; greift nur, wenn vor der Schreibmarke
 * ausschliesslich das Kürzel in der Zeile steht und die Zeile noch keine Liste ist.
 */
export function autoFormatList(): boolean {
  const target = selectionInBody()
  if (!target || !target.range.collapsed) return false
  const { body, range } = target

  const lines = selectedLines(body, range)
  const line = lines[0]
  if (!line || lines.length !== 1 || inList(line)) return false

  const head = document.createRange()
  head.selectNodeContents(line)
  head.setEnd(range.startContainer, range.startOffset)
  const typed = head.toString()
  const bullet = BULLET.test(typed)
  if (!bullet && !NUMBER.test(typed)) return false
  const first = bullet ? 1 : parseInt(typed, 10)

  head.deleteContents()
  // Übrig bleibt oft ein leerer Textknoten. Ohne <br> hat die Zeile dann keine Höhe, Chromium
  // setzt die Schreibmarke in die Zeile davor, und die Liste landete auf der falschen Zeile.
  for (const n of [...line.childNodes]) if (n.nodeType === Node.TEXT_NODE && !n.textContent) n.remove()
  if (!line.firstChild) line.appendChild(document.createElement('br'))
  const caret = document.createRange()
  caret.setStart(line, 0)
  caret.collapse(true)
  const sel = window.getSelection()
  sel?.removeAllRanges()
  sel?.addRange(caret)

  document.execCommand(bullet ? 'insertUnorderedList' : 'insertOrderedList')
  if (first !== 1) {
    // „5. “ beginnt die Liste bei 5 — so lässt sich eine unterbrochene Nummerierung fortsetzen.
    const anchor = window.getSelection()?.anchorNode
    const el = anchor instanceof Element ? anchor : anchor?.parentElement
    const list = el?.closest('ol')
    if (list && body.contains(list)) list.setAttribute('start', String(first))
  }
  fireInput(body)
  return true
}
