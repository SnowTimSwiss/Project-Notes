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
