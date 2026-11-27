/**
 * Text aus einem Sprachmodell → HTML für einen Textblock.
 *
 * Wichtig ist die Reihenfolge: **erst** wird restlos alles maskiert, **dann** werden die paar
 * erlaubten Auszeichnungen wieder eingesetzt. Dadurch kann aus dem Modell prinzipiell kein
 * Markup in die Seite gelangen — es gibt keinen Pfad, auf dem sein Text als HTML gelesen wird.
 * Das ist der Grund, warum hier nicht einfach sanitizeHtml() genügt: der Sanitizer braucht ein
 * DOM und liefe nur im Renderer, Änderungen an geschlossenen Seiten passieren aber im
 * Hauptprozess.
 */

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}

/** Fett und kursiv — mehr Auszeichnung braucht eine eingefügte Notiz nicht. */
function inline(escaped: string): string {
  return escaped
    .replace(/\*\*(.+?)\*\*/g, '<b>$1</b>')
    .replace(/(^|[^*])\*([^*]+?)\*(?!\*)/g, '$1<i>$2</i>')
    .replace(/`([^`]+?)`/g, '<code>$1</code>')
}

/**
 * Unterstützt die Teilmenge, die beim Mitschreiben zählt: Überschriften (#, ##, ###),
 * Aufzählungen (-, *), nummerierte Listen und Absätze. Alles andere wird Fliesstext.
 */
const TAG_WORDS: Record<string, string> = {
  wichtig: 'important',
  frage: 'question',
  idee: 'idea',
  definition: 'definition'
}

function taggedLine(line: string): { tag: string; text: string } | null {
  const box = /^(?:[-*]\s+)?\[( |x|X)\]\s+(.*)$/.exec(line)
  if (box) return { tag: box[1] === ' ' ? 'todo' : 'done', text: box[2] }
  const word = /^\((Wichtig|Frage|Idee|Definition)\)\s+(.*)$/i.exec(line)
  if (word) return { tag: TAG_WORDS[word[1].toLowerCase()], text: word[2] }
  return null
}

export function textToHtml(text: string): string {
  const lines = text.replace(/\r\n?/g, '\n').split('\n')
  const out: string[] = []
  let list: 'ul' | 'ol' | null = null

  const closeList = (): void => {
    if (list) {
      out.push(`</${list}>`)
      list = null
    }
  }

  for (const raw of lines) {
    const line = raw.trim()
    if (!line) {
      closeList()
      continue
    }

    // Getaggte Zeilen — dieselben Marken, mit denen der Digest sie dem Modell zeigt (tagPrefix):
    // „[ ] …" Aufgabe, „[x] …" erledigt, „(Wichtig) …", „(Frage) …", „(Idee) …", „(Definition) …".
    const tagged = taggedLine(line)
    if (tagged) {
      closeList()
      out.push(`<div data-tag="${tagged.tag}">${inline(escapeHtml(tagged.text))}</div>`)
      continue
    }

    const heading = /^(#{1,3})\s+(.*)$/.exec(line)
    if (heading) {
      closeList()
      const level = heading[1].length
      out.push(`<h${level}>${inline(escapeHtml(heading[2]))}</h${level}>`)
      continue
    }

    const bullet = /^[-*]\s+(.*)$/.exec(line)
    if (bullet) {
      if (list !== 'ul') {
        closeList()
        out.push('<ul>')
        list = 'ul'
      }
      out.push(`<li>${inline(escapeHtml(bullet[1]))}</li>`)
      continue
    }

    const numbered = /^\d+[.)]\s+(.*)$/.exec(line)
    if (numbered) {
      if (list !== 'ol') {
        closeList()
        out.push('<ol>')
        list = 'ol'
      }
      out.push(`<li>${inline(escapeHtml(numbered[1]))}</li>`)
      continue
    }

    closeList()
    out.push(`<p>${inline(escapeHtml(line))}</p>`)
  }
  closeList()
  return out.join('')
}
