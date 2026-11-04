import * as pdfjs from 'pdfjs-dist'
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url'
import { ulid } from 'ulid'
import type { FileElement, ImageElement, PdfPageElement } from '@shared/types.js'
import { FILE_BOX } from '@shared/elements.js'

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl

/** Breite, auf die eingefügte Folien/Bilder skaliert werden (Seiteneinheiten). */
const TARGET_WIDTH = 860
const PAGE_GAP = 28

function extensionOf(file: File): string {
  const fromName = file.name.includes('.') ? file.name.split('.').pop()! : ''
  if (fromName) return fromName
  return file.type.split('/')[1] ?? 'bin'
}

async function imageElement(
  file: File,
  sectionPath: string,
  x: number,
  y: number,
  z: number
): Promise<ImageElement> {
  const bytes = new Uint8Array(await file.arrayBuffer())
  const bitmap = await createImageBitmap(new Blob([bytes], { type: file.type }))
  const asset = await window.notes.importAsset(sectionPath, bytes, extensionOf(file))
  const scale = Math.min(1, TARGET_WIDTH / bitmap.width)
  return {
    kind: 'image',
    id: ulid(),
    x,
    y,
    w: Math.round(bitmap.width * scale),
    h: Math.round(bitmap.height * scale),
    z,
    asset,
    naturalW: bitmap.width,
    naturalH: bitmap.height
  }
}

/**
 * Legt die PDF genau einmal als Ganzes im Vault ab und misst nur die Seitengrößen — gerastert
 * wird erst zur Anzeigezeit (siehe PdfPageBlock), sonst bräuchte jede Seite ihre eigene Bilddatei
 * und aus einer 100-seitigen Vorlesungsfolie würden allein 100 Dateien im Vault.
 */
async function pdfElements(
  file: File,
  sectionPath: string,
  x: number,
  y: number,
  z: number
): Promise<PdfPageElement[]> {
  const bytes = new Uint8Array(await file.arrayBuffer())
  // Reihenfolge wichtig: pdf.js übergibt den Buffer per Transfer an seinen Worker, danach ist
  // `bytes` geleert (detached) — also erst ablegen, dann erst an pdf.js geben.
  const asset = await window.notes.importAsset(sectionPath, bytes, 'pdf')
  const doc = await pdfjs.getDocument({ data: bytes }).promise
  const elements: PdfPageElement[] = []
  let cursorY = y

  for (let pageNo = 1; pageNo <= doc.numPages; pageNo++) {
    const page = await doc.getPage(pageNo)
    const { width, height } = page.getViewport({ scale: 1 })
    const scale = Math.min(1, TARGET_WIDTH / width)

    elements.push({
      kind: 'pdf',
      id: ulid(),
      x,
      y: cursorY,
      w: Math.round(width * scale),
      h: Math.round(height * scale),
      z: z + pageNo,
      asset,
      page: pageNo
    })
    cursorY += Math.round(height * scale) + PAGE_GAP
  }
  return elements
}

/** Hängt eine Datei unverändert an die Seite — der Rückfallweg für alles Nicht-Malbare. */
async function fileAttachment(
  file: File,
  sectionPath: string,
  x: number,
  y: number,
  z: number
): Promise<FileElement> {
  const bytes = new Uint8Array(await file.arrayBuffer())
  const asset = await window.notes.importAsset(sectionPath, bytes, extensionOf(file))
  return { kind: 'file', id: ulid(), x, y, z, asset, name: file.name, size: file.size }
}

/** Wie ein eingefügtes PDF auf der Seite landet — wie in OneNote fragt die App bei PDFs nach. */
export type PdfImportMode = 'printout' | 'printout+link' | 'link'

export function containsPdf(files: File[]): boolean {
  return files.some((f) => f.type === 'application/pdf' || f.name.toLowerCase().endsWith('.pdf'))
}

/**
 * Wandelt Dateien in Seiten-Elemente: PDFs je nach `pdfMode` seitenweise als beschreibbare Bilder
 * und/oder als Anlage, Bilder direkt. Alles andere — und alles, was beim Rastern scheitert
 * (kaputtes oder passwortgeschütztes PDF, unbekanntes Bildformat) — landet als Anlage auf der
 * Seite statt stillschweigend im Nichts.
 */
export async function filesToElements(
  files: File[],
  sectionPath: string,
  at: { x: number; y: number },
  startZ: number,
  pdfMode: PdfImportMode = 'printout'
): Promise<(ImageElement | PdfPageElement | FileElement)[]> {
  const result: (ImageElement | PdfPageElement | FileElement)[] = []
  let cursorY = at.y

  const addAttachment = async (file: File, z: number): Promise<void> => {
    result.push(await fileAttachment(file, sectionPath, at.x, cursorY, z))
    cursorY += FILE_BOX.h + PAGE_GAP
  }

  for (const file of files) {
    const isPdf = file.type === 'application/pdf' || file.name.toLowerCase().endsWith('.pdf')

    // "Nur Link" überspringt das Rastern ganz — die Datei bleibt nur eine Anlage zum Öffnen.
    if (isPdf && pdfMode === 'link') {
      await addAttachment(file, startZ + result.length)
      continue
    }

    // Wie in OneNote steht die Anlage bei "Ausdruck + Link" oben, der Ausdruck folgt darunter.
    if (isPdf && pdfMode === 'printout+link') await addAttachment(file, startZ + result.length)

    const z = startZ + result.length
    const drawn = isPdf
      ? await pdfElements(file, sectionPath, at.x, cursorY, z).catch(() => [])
      : file.type.startsWith('image/')
        ? await imageElement(file, sectionPath, at.x, cursorY, z).then(
            (el) => [el],
            () => []
          )
        : []

    if (drawn.length) {
      result.push(...drawn)
      cursorY = (drawn.at(-1)?.y ?? cursorY) + (drawn.at(-1)?.h ?? 0) + PAGE_GAP
    } else if (pdfMode !== 'printout+link') {
      await addAttachment(file, z)
    }
  }
  return result
}

export function assetUrl(sectionPath: string, asset: string): string {
  const path = `${sectionPath}/assets/${asset}`
    .split('/')
    .map((part) => encodeURIComponent(part))
    .join('/')
  return `notes-asset://vault/${path}`
}
