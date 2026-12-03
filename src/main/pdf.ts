import { nativeImage } from 'electron'

/**
 * Baut aus Blattbildern (PNG, Base64 mit oder ohne data:-Präfix) ein PDF — eine Seite pro Bild,
 * in A4-Breite, Höhe nach Seitenverhältnis. Das Zerschneiden in Blätter macht schon der Renderer
 * (rasterizeSheets). Bewusst von Hand geschrieben: ein PDF aus lauter JPEG-Bildern braucht kein
 * zusätzliches Paket.
 */
const WIDTH_PT = 595.28
const MAX_HEIGHT_PT = 14000

/** Der Renderer liefert reines Base64. createFromDataURL() erwartete ein data:-Präfix und gab für
 *  reines Base64 ein leeres Bild zurück — deshalb schlug der Export bei jeder Seite fehl. */
function decodePng(image: string): Electron.NativeImage {
  const comma = image.startsWith('data:') ? image.indexOf(',') : -1
  return nativeImage.createFromBuffer(Buffer.from(image.slice(comma + 1), 'base64'))
}

export function buildPdf(images: string[]): Buffer {
  const pages = images.map((data) => {
    const image = decodePng(data)
    const { width, height } = image.getSize()
    if (!width || !height) throw new Error('Eine Seite konnte nicht in ein Bild umgewandelt werden.')
    let w = WIDTH_PT
    let h = (WIDTH_PT * height) / width
    if (h > MAX_HEIGHT_PT) {
      w *= MAX_HEIGHT_PT / h
      h = MAX_HEIGHT_PT
    }
    return { jpeg: image.toJPEG(92), px: { width, height }, w, h }
  })

  const chunks: Buffer[] = []
  let offset = 0
  const offsets: number[] = []
  const push = (data: string | Buffer): void => {
    const buf = typeof data === 'string' ? Buffer.from(data, 'latin1') : data
    chunks.push(buf)
    offset += buf.length
  }
  const object = (n: number, ...body: (string | Buffer)[]): void => {
    offsets[n] = offset
    push(`${n} 0 obj\n`)
    for (const part of body) push(part)
    push('\nendobj\n')
  }

  push(Buffer.from([0x25, 0x50, 0x44, 0x46, 0x2d, 0x31, 0x2e, 0x34, 0x0a, 0x25, 0xe2, 0xe3, 0xcf, 0xd3, 0x0a]))
  object(1, '<< /Type /Catalog /Pages 2 0 R >>')
  object(2, `<< /Type /Pages /Count ${pages.length} /Kids [${pages.map((_, i) => `${3 + i * 3} 0 R`).join(' ')}] >>`)

  pages.forEach((p, i) => {
    const page = 3 + i * 3
    const content = `q ${p.w.toFixed(2)} 0 0 ${p.h.toFixed(2)} 0 0 cm /Im0 Do Q`
    object(
      page,
      `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${p.w.toFixed(2)} ${p.h.toFixed(2)}] ` +
        `/Resources << /XObject << /Im0 ${page + 2} 0 R >> >> /Contents ${page + 1} 0 R >>`
    )
    object(page + 1, `<< /Length ${content.length} >>\nstream\n${content}\nendstream`)
    object(
      page + 2,
      `<< /Type /XObject /Subtype /Image /Width ${p.px.width} /Height ${p.px.height} ` +
        `/ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length ${p.jpeg.length} >>\nstream\n`,
      p.jpeg,
      '\nendstream'
    )
  })

  const count = 3 + pages.length * 3
  const xref = offset
  push(`xref\n0 ${count}\n0000000000 65535 f \n`)
  for (let n = 1; n < count; n++) push(`${String(offsets[n]).padStart(10, '0')} 00000 n \n`)
  push(`trailer\n<< /Size ${count} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`)
  return Buffer.concat(chunks)
}
