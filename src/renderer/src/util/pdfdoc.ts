import * as pdfjs from 'pdfjs-dist'

/**
 * Ein pdf.js-Dokument pro PDF, nicht pro Seiten-Element: eine 100-seitige Vorlesung liegt als
 * 100 Elemente auf der Seite, soll aber nur einmal geparst werden. Lag früher in PdfPageBlock;
 * seit auch der Rasterer für den Assistenten PDF-Seiten zeichnet, brauchen es zwei Stellen.
 *
 * Die Bytes kommen bewusst per IPC statt per pdf.js-eigenem fetch() gegen notes-asset:// — pdf.js
 * fetcht im Worker, und das gegen ein privilegiertes Custom-Schema CORS-frei zu bekommen, ist ein
 * Fass ohne Boden. importAsset/readPage laufen längst so, hier also derselbe bewährte Weg.
 */
const docCache = new Map<string, Promise<pdfjs.PDFDocumentProxy>>()

export function loadPdfDoc(sectionPath: string, asset: string): Promise<pdfjs.PDFDocumentProxy> {
  const key = `${sectionPath}/${asset}`
  let doc = docCache.get(key)
  if (!doc) {
    doc = window.notes
      .readAsset(sectionPath, asset)
      .then((bytes) => pdfjs.getDocument({ data: bytes }).promise)
    doc.catch(() => docCache.delete(key))
    docCache.set(key, doc)
  }
  return doc
}

/**
 * Höchstens so viele Seiten werden gleichzeitig gerastert. Eine 150-seitige PDF legt 150 Elemente
 * auf die Seite; wurden alle auf einmal angestossen, hing die Oberfläche, bis die letzte fertig
 * war. Mit wenigen Plätzen bleibt zwischen den Seiten Luft für Eingaben und Zeichnen.
 */
const MAX_PARALLEL = 2
let running = 0
const waiting: Array<() => void> = []

export function acquireRenderSlot(): Promise<() => void> {
  const release = (): void => {
    running--
    waiting.shift()?.()
  }
  if (running < MAX_PARALLEL) {
    running++
    return Promise.resolve(release)
  }
  return new Promise((resolve) => {
    waiting.push(() => {
      running++
      resolve(release)
    })
  })
}
