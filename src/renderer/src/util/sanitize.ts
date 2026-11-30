import { TAG_IDS } from '@shared/tags.js'

// BLOCKQUOTE steht hier, weil execCommand('indent') in Chromium genau das erzeugt: einen
// Blockquote mit margin-left. Ohne ihn (und ohne margin in safeStyle) hat der Sanitizer jede
// Einrückung beim nächsten Speichern wieder weggeräumt — das Einrücken „ging nicht".
const ALLOWED_TAGS = new Set([
  'B', 'STRONG', 'I', 'EM', 'U', 'S', 'BR', 'P', 'DIV', 'SPAN',
  'UL', 'OL', 'LI', 'H1', 'H2', 'H3', 'CODE', 'PRE', 'A', 'FONT', 'BLOCKQUOTE'
])

// Ausrichtung landet als style="text-align:…" auf dem Blockelement — auch auf Überschriften und
// Listenpunkten. Was in style stehen darf, begrenzt weiterhin safeStyle().
const STYLE_ONLY = new Set(['style'])

// Zeilen dürfen ein Tag tragen (siehe shared/tags.ts) — der Wert wird unten gegen die Liste geprüft.
const STYLE_TAG = new Set(['style', 'data-tag'])

const ALLOWED_ATTRS: Record<string, Set<string>> = {
  A: new Set(['href', 'title']),
  SPAN: STYLE_ONLY,
  FONT: new Set(['color']),
  DIV: STYLE_TAG,
  P: STYLE_TAG,
  H1: STYLE_TAG,
  H2: STYLE_TAG,
  H3: STYLE_TAG,
  UL: STYLE_ONLY,
  // start: Nummerierung ab einer anderen Zahl als 1 („5. “ am Zeilenanfang).
  OL: new Set(['style', 'start']),
  LI: STYLE_TAG,
  BLOCKQUOTE: STYLE_ONLY
}

/** Nur Farbe/Gewicht/Kursiv/Ausrichtung aus style übernehmen — kein url(), kein position, kein content. */
function safeStyle(value: string): string {
  return value
    .split(';')
    .map((d) => d.trim())
    .filter((d) =>
      /^(color|background-color|font-weight|font-style|text-decoration|text-align)\s*:\s*[#\w(),.%\s-]+$/i.test(d) ||
      // Einrückung: der Blockquote aus execCommand('indent') bringt margin mit, Listen nicht.
      /^(margin|margin-left|padding|padding-left|border)\s*:\s*[\w.%\s-]+$/i.test(d) ||
      /^font-size\s*:\s*\d{1,3}(\.\d+)?(px|em)$/i.test(d)
    )
    .join('; ')
}

/**
 * Erlaubt nur eine kleine Auszeichnungs-Teilmenge. Gilt für Einfügen aus der Zwischenablage
 * **und** für gespeicherte Seiten — eine über Nextcloud synchronisierte Datei ist keine
 * vertrauenswürdige Quelle.
 */
export function sanitizeHtml(html: string): string {
  const template = document.createElement('template')
  template.innerHTML = html

  const walk = (node: Node): void => {
    for (const child of [...node.childNodes]) {
      if (child.nodeType === Node.TEXT_NODE) continue

      if (child.nodeType !== Node.ELEMENT_NODE) {
        child.remove()
        continue
      }

      const el = child as Element
      if (!ALLOWED_TAGS.has(el.tagName)) {
        // Inhalt behalten, Hülle verwerfen.
        const parent = el.parentNode
        while (el.firstChild) parent?.insertBefore(el.firstChild, el)
        el.remove()
        continue
      }

      const allowed = ALLOWED_ATTRS[el.tagName] ?? new Set<string>()
      for (const attr of [...el.attributes]) {
        if (!allowed.has(attr.name)) {
          el.removeAttribute(attr.name)
          continue
        }
        if (attr.name === 'data-tag' && !TAG_IDS.has(attr.value)) {
          el.removeAttribute('data-tag')
          continue
        }
        if (attr.name === 'style') {
          const safe = safeStyle(attr.value)
          if (safe) el.setAttribute('style', safe)
          else el.removeAttribute('style')
        }
        if (attr.name === 'start' && !/^\d{1,4}$/.test(attr.value)) {
          el.removeAttribute('start')
          continue
        }
        // note:// sind interne Verknüpfungen auf Seite/Abschnitt/Notizbuch im selben Vault.
        if (attr.name === 'href' && !/^(https?:|mailto:|note:)/i.test(attr.value)) {
          el.removeAttribute('href')
        }
      }
      walk(el)
    }
  }

  walk(template.content)
  return template.innerHTML
}

export function htmlToPlainText(html: string): string {
  const div = document.createElement('div')
  div.innerHTML = sanitizeHtml(html)
  return (div.textContent ?? '').trim()
}
