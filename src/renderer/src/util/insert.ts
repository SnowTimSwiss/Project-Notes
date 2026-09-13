import * as pdfjs from 'pdfjs-dist'
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url'
import { ulid } from 'ulid'
import type { FileElement, ImageElement } from '@shared/types.js'
import { FILE_BOX } from './elements.js'

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl

/** Breite, auf die eingefügte Folien/Bilder skaliert werden (Seiteneinheiten). */
const TARGET_WIDTH = 860
/** Folien werden doppelt so groß gerastert, damit sie beim Reinzoomen scharf bleiben. */
const PDF_SCALE = 2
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

async function pdfElements(
  file: File,
  sectionPath: string,
  x: number,
  y: number,
  z: number
): Promise<ImageElement[]> {
  const bytes = new Uint8Array(await file.arrayBuffer())
  const doc = await pdfjs.getDocument({ data: bytes }).promise
  const elements: ImageElement[] = []
  let cursorY = y

  for (let pageNo = 1; pageNo <= doc.numPages; pageNo++) {
    const page = await doc.getPage(pageNo)
    const viewport = page.getViewport({ scale: PDF_SCALE })
    const canvas = document.createElement('canvas')
    canvas.width = Math.ceil(viewport.width)
    canvas.height = Math.ceil(viewport.height)
    const context = canvas.getContext('2d')
    if (!context) continue

    await page.render({ canvas, canvasContext: context, viewport }).promise
    const blob = await new Promise<Blob | null>((res) => canvas.toBlob(res, 'image/png'))
    if (!blob) continue

    const pngBytes = new Uint8Array(await blob.arrayBuffer())
    const asset = await window.notes.importAsset(sectionPath, pngBytes, 'png')
    const width = viewport.width / PDF_SCALE
    const height = viewport.height / PDF_SCALE
    const scale = Math.min(1, TARGET_WIDTH / width)

    elements.push({
      kind: 'image',
      id: ulid(),
      x,
      y: cursorY,
      w: Math.round(width * scale),
      h: Math.round(height * scale),
      z: z + pageNo,
      asset,
      naturalW: canvas.width,
      naturalH: canvas.height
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

/**
 * Wandelt Dateien in Seiten-Elemente: PDFs seitenweise als beschreibbare Bilder, Bilder direkt.
 * Alles andere — und alles, was beim Rastern scheitert (kaputtes oder passwortgeschütztes PDF,
 * unbekanntes Bildformat) — landet als Anlage auf der Seite statt stillschweigend im Nichts.
 */
export async function filesToElements(
  files: File[],
  sectionPath: string,
  at: { x: number; y: number },
  startZ: number
): Promise<(ImageElement | FileElement)[]> {
  const result: (ImageElement | FileElement)[] = []
  let cursorY = at.y

  for (const file of files) {
    const isPdf = file.type === 'application/pdf' || file.name.toLowerCase().endsWith('.pdf')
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
    } else {
      result.push(await fileAttachment(file, sectionPath, at.x, cursorY, z))
      cursorY += FILE_BOX.h + PAGE_GAP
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
