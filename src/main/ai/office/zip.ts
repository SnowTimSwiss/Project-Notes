import { deflateRawSync, inflateRawSync } from 'node:zlib'

/**
 * Ein ZIP-Archiv lesen und wieder zusammensetzen — mehr braucht es für .docx, .pptx und .xlsx
 * nicht, denn die sind genau das: ein ZIP voller XML-Dateien.
 *
 * Absichtlich ohne zusätzliches Paket. Die Formate sind hier kein Selbstzweck, sondern ein Weg,
 * an den Text zu kommen; eine Office-Bibliothek einzubinden wäre für diesen Zweck viel Abhängigkeit
 * für wenig Ertrag — und installieren liesse sie sich in dieser Umgebung ohnehin nicht.
 *
 * Nicht unterstützt: ZIP64 (ab 65535 Einträgen oder 4 GB) und Verschlüsselung. Beides kommt bei
 * Office-Dateien aus der Praxis nicht vor; wenn doch, sagt der Leser es deutlich.
 */

export interface ZipEntry {
  name: string
  data: Buffer
}

const SIG_EOCD = 0x06054b50
const SIG_CENTRAL = 0x02014b50
const SIG_LOCAL = 0x04034b50

/** CRC-32 wie im ZIP-Format. Tabelle einmal aufbauen und behalten. */
const CRC_TABLE = (() => {
  const table = new Int32Array(256)
  for (let i = 0; i < 256; i++) {
    let c = i
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
    table[i] = c
  }
  return table
})()

function crc32(buf: Buffer): number {
  let c = -1
  for (const byte of buf) c = CRC_TABLE[(c ^ byte) & 0xff] ^ (c >>> 8)
  return (c ^ -1) >>> 0
}

export function readZip(buf: Buffer): ZipEntry[] {
  // Das Ende-Verzeichnis steht hinten und kann einen Kommentar hinter sich haben, also rückwärts
  // suchen statt an einer festen Stelle nachsehen.
  let eocd = -1
  for (let i = buf.length - 22; i >= 0 && i > buf.length - 22 - 0xffff; i--) {
    if (buf.readUInt32LE(i) === SIG_EOCD) {
      eocd = i
      break
    }
  }
  if (eocd < 0) throw new Error('Das ist keine ZIP-Datei (kein Endverzeichnis gefunden).')

  const count = buf.readUInt16LE(eocd + 10)
  let offset = buf.readUInt32LE(eocd + 16)
  if (count === 0xffff || offset === 0xffffffff) {
    throw new Error('ZIP64-Archive werden hier nicht unterstützt.')
  }

  const entries: ZipEntry[] = []
  for (let i = 0; i < count; i++) {
    if (buf.readUInt32LE(offset) !== SIG_CENTRAL) throw new Error('Beschädigtes ZIP-Verzeichnis.')
    const method = buf.readUInt16LE(offset + 10)
    const compSize = buf.readUInt32LE(offset + 20)
    const nameLen = buf.readUInt16LE(offset + 28)
    const extraLen = buf.readUInt16LE(offset + 30)
    const commentLen = buf.readUInt16LE(offset + 32)
    const localAt = buf.readUInt32LE(offset + 42)
    const name = buf.toString('utf8', offset + 46, offset + 46 + nameLen)

    if (buf.readUInt32LE(localAt) !== SIG_LOCAL) throw new Error(`Beschädigter Eintrag „${name}".`)
    // Der lokale Kopf hat eigene Längen für Name und Extrafeld — die des Verzeichnisses passen
    // dafür nicht, das ist eine beliebte Fehlerquelle.
    const dataAt = localAt + 30 + buf.readUInt16LE(localAt + 26) + buf.readUInt16LE(localAt + 28)
    const raw = buf.subarray(dataAt, dataAt + compSize)

    if (method === 0) entries.push({ name, data: Buffer.from(raw) })
    else if (method === 8) entries.push({ name, data: inflateRawSync(raw) })
    else throw new Error(`„${name}" ist mit Verfahren ${method} gepackt, das kennen wir nicht.`)

    offset += 46 + nameLen + extraLen + commentLen
  }
  return entries
}

export function writeZip(entries: ZipEntry[]): Buffer {
  const locals: Buffer[] = []
  const central: Buffer[] = []
  let offset = 0

  // OpenDocument schreibt vor, dass „mimetype" der erste Eintrag ist und UNGEPACKT abgelegt wird:
  // daran erkennen Programme die Art der Datei, ohne das Archiv zu entpacken. Wird die Datei
  // stattdessen gepackt (sie ist so kurz, dass Deflate sie zufällig um zwei Bytes schrumpft),
  // hält LibreOffice das Dokument für beschädigt — es öffnet dann gar nicht oder nur nach
  // Reparatur, und der Benutzer sieht seine Änderung nicht.
  const ordered = [...entries].sort(
    (a, b) => Number(b.name === 'mimetype') - Number(a.name === 'mimetype')
  )

  for (const entry of ordered) {
    const name = Buffer.from(entry.name, 'utf8')
    const packed = deflateRawSync(entry.data, { level: 9 })
    // Gepackt grösser als roh? Dann ungepackt ablegen — kommt bei winzigen XML-Dateien vor.
    const useDeflate = entry.name !== 'mimetype' && packed.length < entry.data.length
    const body = useDeflate ? packed : entry.data
    const crc = crc32(entry.data)

    const local = Buffer.alloc(30)
    local.writeUInt32LE(SIG_LOCAL, 0)
    local.writeUInt16LE(20, 4) // benötigte Version
    local.writeUInt16LE(useDeflate ? 8 : 0, 8)
    local.writeUInt32LE(crc, 14)
    local.writeUInt32LE(body.length, 18)
    local.writeUInt32LE(entry.data.length, 22)
    local.writeUInt16LE(name.length, 26)
    locals.push(local, name, body)

    const dir = Buffer.alloc(46)
    dir.writeUInt32LE(SIG_CENTRAL, 0)
    dir.writeUInt16LE(20, 4) // erzeugende Version
    dir.writeUInt16LE(20, 6)
    dir.writeUInt16LE(useDeflate ? 8 : 0, 10)
    dir.writeUInt32LE(crc, 16)
    dir.writeUInt32LE(body.length, 20)
    dir.writeUInt32LE(entry.data.length, 24)
    dir.writeUInt16LE(name.length, 28)
    dir.writeUInt32LE(offset, 42)
    central.push(dir, name)

    offset += 30 + name.length + body.length
  }

  const directory = Buffer.concat(central)
  const eocd = Buffer.alloc(22)
  eocd.writeUInt32LE(SIG_EOCD, 0)
  eocd.writeUInt16LE(ordered.length, 8)
  eocd.writeUInt16LE(ordered.length, 10)
  eocd.writeUInt32LE(directory.length, 12)
  eocd.writeUInt32LE(offset, 16)

  return Buffer.concat([...locals, directory, eocd])
}
