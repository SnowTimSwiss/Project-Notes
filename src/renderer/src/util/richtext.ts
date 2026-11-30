/**
 * Formatierbefehle für die Textblöcke. Word/OneNote-Logik: die Schaltflächen im Menüband wirken
 * auf die zuletzt im Text gesetzte Auswahl — auch wenn der Klick auf ein <select> den Fokus
 * kurz aus dem Textblock zieht. Darum merkt sich dieses Modul laufend die letzte Auswahl
 * innerhalb eines `.text-block-body` und stellt sie vor jedem Befehl wieder her.
 */

let saved: Range | null = null

/** Auswahlstufen des Schriftgrad-Felds; dieselbe Leiter benutzen auch A▲/A▼. */
export const FONT_SIZES = [10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 40, 48, 64]

/** Schriftgröße eines frischen Textblocks — steht so in styles.css an `.text-block-body`. */
export const DEFAULT_FONT_SIZE = 16

function bodyOf(node: Node | null | undefined): HTMLElement | null {
  if (!node) return null
  const el = node instanceof Element ? node : node.parentElement
  return el?.closest<HTMLElement>('.text-block-body') ?? null
}

/** Einmal beim App-Start aufrufen. */
export function watchSelection(): () => void {
  const onChange = (): void => {
    const sel = window.getSelection()
    if (!sel?.rangeCount) return
    const range = sel.getRangeAt(0)
    if (!bodyOf(range.startContainer)) return
    saved = range.cloneRange()
  }
  document.addEventListener('selectionchange', onChange)
  return () => document.removeEventListener('selectionchange', onChange)
}

/**
 * Merkt die Auswahl sofort statt über das (in Chromium verzögerte) selectionchange. Nötig überall
 * dort, wo im selben Augenblick der Fokus weggeht — etwa beim „@", das die Verknüpfungssuche
 * öffnet.
 */
export function saveSelectionNow(): void {
  const sel = window.getSelection()
  if (!sel?.rangeCount) return
  const range = sel.getRangeAt(0)
  if (bodyOf(range.startContainer)) saved = range.cloneRange()
}

/** Text der zuletzt gemerkten Auswahl — leer, wenn nur die Schreibmarke steht. */
export function savedSelectionText(): string {
  if (!saved || saved.collapsed || !document.contains(saved.startContainer)) return ''
  return saved.toString().trim()
}

/** Setzt den Cursor zurück in den zuletzt bearbeiteten Textblock. */
export function restoreTextFocus(): void {
  focusSaved()
}

/** Gibt es überhaupt einen Textblock, auf den sich ein Befehl beziehen kann? */
export function hasTextTarget(): boolean {
  return saved !== null && document.contains(saved.startContainer)
}

function focusSaved(): HTMLElement | null {
  // Der Fokus kann noch im Textblock liegen (Klick auf eine Schaltfläche mit preventDefault) —
  // dann ist die lebende Auswahl die bessere Quelle als der gemerkte Bereich.
  const active = bodyOf(document.activeElement)
  if (active) return active

  if (!saved || !document.contains(saved.startContainer)) return null
  const body = bodyOf(saved.startContainer)
  if (!body) return null
  body.focus({ preventScroll: true })
  const sel = window.getSelection()
  sel?.removeAllRanges()
  sel?.addRange(saved)
  return body
}

export function exec(command: string, value?: string): void {
  if (!focusSaved()) return
  document.execCommand(command, false, value)
}

export function queryState(command: string): boolean {
  try {
    return document.queryCommandState(command)
  } catch {
    return false
  }
}

/**
 * execCommand kennt keine Pixelgrößen, nur die sieben HTML-Legacy-Stufen. Trick: Stufe 7 anwenden
 * (kommt in echtem Fließtext praktisch nie vor) und die frisch erzeugten <font size="7">
 * anschließend durch <span style="font-size:…px"> ersetzen — dieselbe Idee wie execCommand
 * foreColor, das schon als <font color> in der sanitize-Whitelist steht.
 */
export function applyFontSize(px: number): void {
  const body = focusSaved()
  if (!body) return
  document.execCommand('fontSize', false, '7')

  const replaced: HTMLSpanElement[] = []
  body.querySelectorAll('font[size="7"]').forEach((f) => {
    const span = document.createElement('span')
    span.style.fontSize = `${px}px`
    span.innerHTML = f.innerHTML
    f.replaceWith(span)
    replaced.push(span)
  })
  if (!replaced.length) return

  // Der Austausch zerstört die Auswahl. Ohne sie wäre der nächste Klick im Menüband (fett,
  // Farbe, …) wirkungslos — also legt sie sich wieder über genau den geänderten Bereich.
  const range = document.createRange()
  range.setStartBefore(replaced[0])
  range.setEndAfter(replaced[replaced.length - 1])
  const sel = window.getSelection()
  sel?.removeAllRanges()
  sel?.addRange(range)
  saved = range.cloneRange()
}

/**
 * Fügt fertiges HTML (eine Verknüpfung) an der gemerkten Stelle ein. `consumeTrigger` löscht
 * vorher ein Zeichen — das getippte „@“, das die Auswahl geöffnet hat.
 */
export function insertHtmlAtCaret(html: string, consumeTrigger = false): boolean {
  if (!focusSaved()) return false
  if (consumeTrigger) removeTriggerAt()
  document.execCommand('insertHTML', false, `${html}&nbsp;`)
  return true
}

/**
 * Löscht das „@" unmittelbar vor der Schreibmarke — und nur dieses. Vorher stand hier ein blindes
 * execCommand('delete'): steht an der Stelle etwas anderes, frisst das ein fremdes Zeichen, statt
 * den Auslöser zu entfernen.
 */
function removeTriggerAt(): void {
  const sel = window.getSelection()
  if (!sel?.rangeCount) return
  const range = sel.getRangeAt(0)
  const node = range.startContainer
  if (!range.collapsed || node.nodeType !== Node.TEXT_NODE || range.startOffset === 0) return
  if (node.textContent?.[range.startOffset - 1] !== '@') return

  const back = document.createRange()
  back.setStart(node, range.startOffset - 1)
  back.setEnd(node, range.startOffset)
  sel.removeAllRanges()
  sel.addRange(back)
  document.execCommand('delete')
}

/** Bereich, auf den sich ein Befehl gerade beziehen würde — lebende Auswahl vor gemerkter. */
function currentRange(): Range | null {
  const sel = window.getSelection()
  if (sel?.rangeCount && bodyOf(sel.getRangeAt(0).startContainer)) return sel.getRangeAt(0)
  if (saved && document.contains(saved.startContainer)) return saved
  return null
}

/**
 * Erstes wirklich beschriftetes Element unterhalb von `node`. Ein Bereich, der einen ganzen
 * Absatz umfasst, beginnt am Container — dessen Schriftgröße ist die des Blocks, nicht die der
 * Überschrift, die darin als Erstes steht. Also bis zur ersten Textstelle hinabsteigen.
 */
function leafOf(node: Node): Element | null {
  let cur: Node = node
  while (cur.firstChild) cur = cur.firstChild
  return cur instanceof Element ? cur : cur.parentElement
}

/**
 * Schriftgröße an der Schreibmarke in Pixeln. Gemessen wird am gerenderten Element statt am
 * HTML: so zählt auch die Größe, die eine Überschrift oder das Grundformat vorgibt — und nicht
 * nur die, die jemand ausdrücklich gesetzt hat.
 */
export function currentFontSize(): number | null {
  const range = currentRange()
  if (!range) return null
  const start = range.startContainer
  const node = start instanceof Element ? (start.childNodes[range.startOffset] ?? start) : start
  const el = leafOf(node)
  if (!el) return null
  const px = Number.parseFloat(window.getComputedStyle(el).fontSize)
  return Number.isFinite(px) ? Math.round(px) : null
}

/** Eine Stufe größer/kleiner — das Word-Verhalten der beiden A-Schaltflächen. */
export function stepFontSize(direction: 1 | -1): void {
  const current = currentFontSize() ?? DEFAULT_FONT_SIZE
  const next =
    direction > 0
      ? FONT_SIZES.find((px) => px > current)
      : [...FONT_SIZES].reverse().find((px) => px < current)
  if (next) applyFontSize(next)
}

/** Textblock und Auswahl, auf die sich ein Befehl bezieht — stellt gemerkte Auswahl wieder her. */
export function selectionInBody(): { body: HTMLElement; range: Range } | null {
  const body = focusSaved()
  if (!body) return null
  const sel = window.getSelection()
  if (sel?.rangeCount && bodyOf(sel.getRangeAt(0).startContainer) === body) {
    return { body, range: sel.getRangeAt(0) }
  }
  return null
}
