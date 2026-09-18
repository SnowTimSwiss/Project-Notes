import type { ZipEntry } from './zip.js'

/**
 * Text aus .docx, .pptx und .xlsx — und wieder hinein.
 *
 * Alle drei sind ZIP-Archive voller XML. Der Assistent braucht daraus nicht das Format, sondern
 * den Inhalt: was steht drin, und lässt sich eine Stelle ändern, ohne die Datei zu zerlegen.
 * Deshalb nur zwei Operationen — vorlesen und Textstellen ersetzen (plus im Word-Dokument einen
 * Absatz anhängen). Alles Weitere gehört in ein Office-Programm.
 */

export type OfficeKind = 'docx' | 'pptx' | 'xlsx' | 'odt' | 'ods' | 'odp'

/** OpenDocument — LibreOffice. Auch ein ZIP, aber mit einer einzigen content.xml statt vieler Teile. */
const ODF: OfficeKind[] = ['odt', 'ods', 'odp']

export function officeKind(ext: string): OfficeKind | null {
  const e = ext.toLowerCase()
  if (e === 'docx' || e === 'docm') return 'docx'
  if (e === 'pptx' || e === 'pptm') return 'pptx'
  if (e === 'xlsx' || e === 'xlsm') return 'xlsx'
  if (e === 'odt' || e === 'ods' || e === 'odp') return e
  // .fodt & Co. sind reines XML ohne ZIP — dafür ist das hier nicht gebaut.
  return null
}

function decode(xml: string): string {
  return xml
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&#(\d+);/g, (_, code: string) => String.fromCodePoint(Number(code)))
    .replace(/&amp;/g, '&')
}

function encode(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
}

function partOf(entries: ZipEntry[], name: string): string | null {
  const hit = entries.find((e) => e.name === name)
  return hit ? hit.data.toString('utf8') : null
}

/** Die Textbausteine eines Teils, in Dokumentreihenfolge. `w:t`, `a:t` oder `t`. */
function textsOf(xml: string, tag: string): string[] {
  const out: string[] = []
  const re = new RegExp(`<${tag}(?:\\s[^>]*)?>([^<]*)</${tag}>`, 'g')
  let m: RegExpExecArray | null
  while ((m = re.exec(xml))) out.push(decode(m[1]))
  return out
}

/** Folien und Blätter heissen slide2.xml, slide10.xml … — also nach Zahl sortieren, nicht nach Text. */
function byNumber(a: ZipEntry, b: ZipEntry): number {
  const num = (name: string): number => Number(/(\d+)\.xml$/.exec(name)?.[1] ?? 0)
  return num(a.name) - num(b.name)
}

function docxText(entries: ZipEntry[]): string {
  const xml = partOf(entries, 'word/document.xml')
  if (!xml) throw new Error('In der .docx fehlt word/document.xml.')
  return xml
    .split(/<\/w:p>/)
    .map((para) => textsOf(para, 'w:t').join(''))
    .filter((line) => line.trim())
    .join('\n')
}

function pptxText(entries: ZipEntry[]): string {
  const slides = entries.filter((e) => /^ppt\/slides\/slide\d+\.xml$/.test(e.name)).sort(byNumber)
  if (!slides.length) throw new Error('In der .pptx sind keine Folien zu finden.')

  return slides
    .map((slide, i) => {
      const xml = slide.data.toString('utf8')
      // Jede Form ist ein eigener Textkörper; die Umbrüche dazwischen machen aus einer Folie
      // eine lesbare Gliederung statt einer Zeile.
      const blocks = xml
        .split(/<\/p:sp>/)
        .map((shape) => textsOf(shape, 'a:t').join(''))
        .filter((t) => t.trim())
      const notes = partOf(entries, `ppt/notesSlides/notesSlide${i + 1}.xml`)
      const noteText = notes ? textsOf(notes, 'a:t').join(' ').trim() : ''
      return (
        `--- Folie ${i + 1} von ${slides.length} ---\n` +
        blocks.join('\n') +
        (noteText ? `\n[Notizen] ${noteText}` : '')
      )
    })
    .join('\n\n')
}

function xlsxText(entries: ZipEntry[]): string {
  const shared = partOf(entries, 'xl/sharedStrings.xml')
  // In der Tabelle stehen Texte nicht in der Zelle, sondern als Nummer in diese Liste.
  const strings = shared
    ? shared.split(/<\/si>/).map((si) => textsOf(si, 't').join(''))
    : []

  const sheets = entries
    .filter((e) => /^xl\/worksheets\/sheet\d+\.xml$/.test(e.name))
    .sort(byNumber)
  if (!sheets.length) throw new Error('In der .xlsx sind keine Blätter zu finden.')

  const names = partOf(entries, 'xl/workbook.xml')
  const sheetNames = names
    ? [...names.matchAll(/<sheet[^>]*name="([^"]*)"/g)].map((m) => decode(m[1]))
    : []

  return sheets
    .map((sheet, i) => {
      const xml = sheet.data.toString('utf8')
      const rows = xml.split(/<\/row>/).map((row) => {
        const cells = [...row.matchAll(/<c\b([^>]*)>([\s\S]*?)<\/c>/g)].map(([, attrs, body]) => {
          const value = /<v>([^<]*)<\/v>/.exec(body)?.[1]
          if (/t="s"/.test(attrs)) return strings[Number(value)] ?? ''
          if (/t="inlineStr"/.test(attrs)) return textsOf(body, 't').join('')
          return value ? decode(value) : ''
        })
        return cells.join(' | ')
      })
      const body = rows.filter((row) => row.replace(/[\s|]/g, '')).join('\n')
      return `--- Blatt ${sheetNames[i] ?? i + 1} ---\n${body}`
    })
    .join('\n\n')
}

/** Alles zwischen den Tags eines Bereichs, Tags weg — für OpenDocument, wo Text verschachtelt liegt. */
function plainText(xml: string): string {
  return decode(xml.replace(/<[^>]+>/g, '')).replace(/[ \t]+/g, ' ').trim()
}

function odfText(kind: OfficeKind, entries: ZipEntry[]): string {
  const xml = partOf(entries, 'content.xml')
  if (!xml) throw new Error('In der OpenDocument-Datei fehlt content.xml.')

  if (kind === 'ods') {
    // Eine Tabelle: Blätter → Zeilen → Zellen. Wiederholte leere Zellen sind komprimiert und
    // werden hier einfach übersprungen.
    return xml
      .split(/<table:table(?=[\s>])/)
      .slice(1)
      .map((sheet, i) => {
        const name = /table:name="([^"]*)"/.exec(sheet)?.[1] ?? String(i + 1)
        const rows = sheet
          .split(/<\/table:table-row>/)
          .map((row) =>
            [...row.matchAll(/<table:table-cell\b[^>]*>([\s\S]*?)<\/table:table-cell>/g)]
              .map(([, body]) => plainText(body))
              .join(' | ')
          )
          .filter((row) => row.replace(/[\s|]/g, ''))
        return `--- Blatt ${name} ---\n${rows.join('\n')}`
      })
      .join('\n\n')
  }

  if (kind === 'odp') {
    const slides = xml.split(/<draw:page(?=[\s>])/).slice(1)
    return slides
      .map((slide, i) => {
        // Der Rest des öffnenden Tags klebt nach dem Trennen noch am Anfang — ohne ihn zu
        // entfernen, landeten seine Attribute im Text der ersten Form.
        const blocks = slide
          .replace(/^[^>]*>/, '')
          .split(/<\/draw:frame>/)
          .map(plainText)
          .filter(Boolean)
        return `--- Folie ${i + 1} von ${slides.length} ---\n${blocks.join('\n')}`
      })
      .join('\n\n')
  }

  return xml
    .split(/<\/text:p>/)
    .map(plainText)
    .filter(Boolean)
    .join('\n')
}

export function officeText(kind: OfficeKind, entries: ZipEntry[]): string {
  if (kind === 'docx') return docxText(entries)
  if (kind === 'pptx') return pptxText(entries)
  if (kind === 'xlsx') return xlsxText(entries)
  return odfText(kind, entries)
}

/* ---------- Ändern ---------- */

/** Welche Teile eines Dokuments Text tragen, und in welchem Tag er steht. */
function textParts(kind: OfficeKind, entries: ZipEntry[]): { entry: ZipEntry; tag: string }[] {
  if (kind === 'docx') {
    return entries
      .filter((e) => /^word\/(document|header\d*|footer\d*|footnotes|endnotes)\.xml$/.test(e.name))
      .map((entry) => ({ entry, tag: 'w:t' }))
  }
  if (kind === 'pptx') {
    return entries
      .filter((e) => /^ppt\/(slides|notesSlides)\/\w+\d+\.xml$/.test(e.name))
      .map((entry) => ({ entry, tag: 'a:t' }))
  }
  if (ODF.includes(kind)) {
    // In OpenDocument steht alles in einer Datei; ein Textstück ist entweder ein ganzer Absatz
    // oder eine hervorgehobene Spanne darin.
    return entries
      .filter((e) => e.name === 'content.xml')
      .flatMap((entry) => [
        { entry, tag: 'text:span' },
        { entry, tag: 'text:p' }
      ])
  }
  // In einer Tabelle liegt der Text fast immer in der gemeinsamen Zeichenkettenliste.
  return entries
    .filter((e) => e.name === 'xl/sharedStrings.xml')
    .map((entry) => ({ entry, tag: 't' }))
}

/**
 * Ersetzt in einem Teil, über Textläufe hinweg.
 *
 * Der Haken an Office-XML: „Kommutativität" kann als fünf einzelne `<w:t>` dastehen, weil Word
 * bei jeder Rechtschreibprüfung neu zerteilt. Deshalb wird der Text eines Absatzes erst wieder
 * zusammengesetzt, dann gesucht, und das Ergebnis landet vollständig im ersten beteiligten Lauf;
 * die übrigen geben ihren Anteil ab. Die Formatierung des ersten Laufs gilt damit für die ganze
 * ersetzte Stelle — das ist die Einschränkung, die dieser Weg kostet.
 */
function replaceInPart(xml: string, tag: string, find: string, replace: string): { xml: string; count: number } {
  const re = new RegExp(`(<${tag}(?:\\s[^>]*)?>)([^<]*)(</${tag}>)`, 'g')
  const runs: { open: string; text: string; start: number; end: number }[] = []
  let m: RegExpExecArray | null
  while ((m = re.exec(xml))) {
    runs.push({ open: m[1], text: decode(m[2]), start: m.index, end: m.index + m[0].length })
  }
  if (!runs.length) return { xml, count: 0 }

  // Volltext mit Merkzettel, welcher Lauf welchen Bereich beisteuert.
  let full = ''
  const spans = runs.map((run) => {
    const span = { from: full.length, to: full.length + run.text.length }
    full += run.text
    return span
  })

  const hits: number[] = []
  for (let at = full.indexOf(find); at >= 0; at = full.indexOf(find, at + find.length)) hits.push(at)
  if (!hits.length) return { xml, count: 0 }

  const next = runs.map((run) => run.text)
  for (const at of hits) {
    const to = at + find.length
    let first = true
    for (let i = 0; i < runs.length; i++) {
      const span = spans[i]
      if (span.to <= at || span.from >= to) continue
      const localFrom = Math.max(0, at - span.from)
      const localTo = Math.min(runs[i].text.length, to - span.from)
      const before = next[i].slice(0, localFrom)
      const after = next[i].slice(localTo)
      // Der Ersatz kommt einmal, in den ersten beteiligten Lauf.
      next[i] = first ? before + replace + after : before + after
      first = false
    }
  }

  // Von hinten nach vorn einsetzen, damit die gemerkten Positionen gültig bleiben.
  let out = xml
  for (let i = runs.length - 1; i >= 0; i--) {
    if (next[i] === runs[i].text) continue
    // Führende oder folgende Leerzeichen wirft Word sonst weg.
    const open = /xml:space/.test(runs[i].open)
      ? runs[i].open
      : runs[i].open.replace(/>$/, ' xml:space="preserve">')
    out = out.slice(0, runs[i].start) + open + encode(next[i]) + `</${tag}>` + out.slice(runs[i].end)
  }
  return { xml: out, count: hits.length }
}

export interface Replacement {
  find: string
  replace: string
}

export function officeReplace(
  kind: OfficeKind,
  entries: ZipEntry[],
  pairs: Replacement[]
): { entries: ZipEntry[]; counts: number[] } {
  const parts = textParts(kind, entries)
  if (!parts.length) throw new Error('In dieser Datei ist kein änderbarer Text zu finden.')

  const counts = pairs.map(() => 0)
  const changed = new Map<string, Buffer>()

  for (const { entry, tag } of parts) {
    let xml = (changed.get(entry.name) ?? entry.data).toString('utf8')
    let touched = false
    pairs.forEach((pair, i) => {
      const res = replaceInPart(xml, tag, pair.find, pair.replace)
      counts[i] += res.count
      if (res.count) {
        xml = res.xml
        touched = true
      }
    })
    if (touched) changed.set(entry.name, Buffer.from(xml, 'utf8'))
  }

  return {
    entries: entries.map((e) => (changed.has(e.name) ? { name: e.name, data: changed.get(e.name)! } : e)),
    counts
  }
}

/**
 * Hängt Absätze ans Ende eines Textdokuments (.docx oder .odt). Für Folien und Tabellen gibt es
 * das nicht — eine Folie ist kein Fliesstext, dort wird nur ersetzt.
 */
export function appendParagraphs(kind: OfficeKind, entries: ZipEntry[], text: string): ZipEntry[] {
  const lines = text.split(/\n/)
  const isOdf = kind === 'odt'
  const partName = isOdf ? 'content.xml' : 'word/document.xml'
  const closing = isOdf ? '</office:text>' : '</w:body>'

  const target = entries.find((e) => e.name === partName)
  if (!target) throw new Error(`In der Datei fehlt ${partName}.`)

  const paragraphs = lines
    .map((line) =>
      isOdf
        ? `<text:p>${encode(line)}</text:p>`
        : `<w:p><w:r><w:t xml:space="preserve">${encode(line)}</w:t></w:r></w:p>`
    )
    .join('')

  const xml = target.data.toString('utf8')
  if (!xml.includes(closing)) throw new Error('Das Dokument hat keinen erkennbaren Textkörper.')
  const next = xml.replace(closing, `${paragraphs}${closing}`)
  return entries.map((e) => (e === target ? { name: e.name, data: Buffer.from(next, 'utf8') } : e))
}

/**
 * Hängt eine Zeile an eine Tabelle — .ods oder .xlsx.
 *
 * Braucht es, weil in einer Tabelle der Text zellenweise liegt: „Wasserfallrassel | 1 | violett"
 * ist eine Darstellung beim Vorlesen, keine Zeichenkette in der Datei. Wer eine Zeile ergänzen
 * will, muss also eine Zeile bauen und nicht einen Text ersetzen.
 */
export function appendRow(kind: OfficeKind, entries: ZipEntry[], cells: string[]): ZipEntry[] {
  const partName = kind === 'ods' ? 'content.xml' : 'xl/worksheets/sheet1.xml'
  const target = entries.find((e) => e.name === partName)
  if (!target) throw new Error(`In der Datei fehlt ${partName}.`)
  const xml = target.data.toString('utf8')

  let next: string
  if (kind === 'ods') {
    if (!xml.includes('</table:table>')) throw new Error('Kein Tabellenblatt gefunden.')
    const row =
      '<table:table-row>' +
      cells
        .map(
          (cell) =>
            `<table:table-cell office:value-type="string"><text:p>${encode(cell)}</text:p></table:table-cell>`
        )
        .join('') +
      '</table:table-row>'
    // Nur ins erste Blatt, und dort ans Ende.
    next = xml.replace('</table:table>', `${row}</table:table>`)
  } else {
    if (!xml.includes('</sheetData>')) throw new Error('Kein Blattinhalt gefunden.')
    const last = [...xml.matchAll(/<row[^>]*\sr="(\d+)"/g)]
      .map((m) => Number(m[1]))
      .reduce((max, n) => Math.max(max, n), 0)
    const rowNo = last + 1
    const row =
      `<row r="${rowNo}">` +
      cells
        .map((cell, i) => {
          // Spaltennamen A, B, … Z, AA — mehr als 702 Spalten hat keine Inventarliste.
          const name =
            i < 26
              ? String.fromCharCode(65 + i)
              : String.fromCharCode(64 + Math.floor(i / 26)) + String.fromCharCode(65 + (i % 26))
          // Zeichenketten direkt in der Zelle statt in der gemeinsamen Liste — spart es, die
          // Liste und alle Zähler darin mitzupflegen.
          return `<c r="${name}${rowNo}" t="inlineStr"><is><t>${encode(cell)}</t></is></c>`
        })
        .join('') +
      '</row>'
    next = xml.replace('</sheetData>', `${row}</sheetData>`)
  }

  return entries.map((e) => (e === target ? { name: e.name, data: Buffer.from(next, 'utf8') } : e))
}

/**
 * Vorschläge, wenn eine gesuchte Stelle nicht vorkommt: echte Textstücke aus der Datei, die ein
 * Wort mit der Suche teilen. Damit korrigiert sich das Modell selbst, statt denselben falschen
 * Aufruf zu wiederholen.
 */
export function officeSuggest(kind: OfficeKind, entries: ZipEntry[], find: string): string[] {
  const words = find
    .split(/[\s|]+/)
    .filter((word) => word.length >= 4)
    .map((word) => word.toLowerCase())
  if (!words.length) return []

  const seen = new Set<string>()
  for (const { entry, tag } of textParts(kind, entries)) {
    const xml = entry.data.toString('utf8')
    for (const text of textsOf(xml, tag)) {
      const clean = text.trim()
      if (clean && words.some((word) => clean.toLowerCase().includes(word))) seen.add(clean)
      if (seen.size >= 5) return [...seen]
    }
  }
  return [...seen]
}
