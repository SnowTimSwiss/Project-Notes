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

/**
 * Einrücken (+1) und Ausrücken (-1) für Tab, Umschalt+Tab und die Menüband-Knöpfe.
 *
 * Listenpunkte rückt der Browser selbst ein (verschachtelte Liste, und aus der obersten Ebene
 * wieder heraus). Normale Zeilen bekommen einen eigenen margin-left in festen Schritten:
 * execCommand('indent') hat dort verschachtelte Blockquotes gebaut, die sich teils nicht mehr
 * zurücknehmen liessen — „mit Tab eingerückt, aber nie wieder zurück".
 */
export function indentSelection(direction: 1 | -1): boolean {
  const target = selectionInBody()
  if (!target) return false
  const { body, range } = target
  const lines = selectedLines(body, range)
  if (!lines.length) return false

  if (inList(lines[0])) {
    document.execCommand(direction === 1 ? 'indent' : 'outdent')
    return true
  }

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

  head.deleteContents()
  if (!line.firstChild) line.appendChild(document.createElement('br'))
  const caret = document.createRange()
  caret.setStart(line, 0)
  caret.collapse(true)
  const sel = window.getSelection()
  sel?.removeAllRanges()
  sel?.addRange(caret)

  document.execCommand(bullet ? 'insertUnorderedList' : 'insertOrderedList')
  fireInput(body)
  return true
}
