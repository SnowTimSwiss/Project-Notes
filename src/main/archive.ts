import { createWriteStream, promises as fs } from 'node:fs'
import { once } from 'node:events'
import { basename, isAbsolute, join, normalize, resolve, sep } from 'node:path'
import { gunzip, createGzip } from 'node:zlib'
import { promisify } from 'node:util'
import { PLACEHOLDER_SUFFIX } from './placeholders.js'
import * as vault from './vault.js'

/**
 * `.projectnotes` — ein Notizbuch in einer einzigen Datei, zum Weitergeben oder Sichern.
 *
 * Aufbau (alles gzip-komprimiert):
 *   "PROJECTNOTES1\n" · 4 Byte Länge L des Kopfes · Kopf (JSON, L Byte) · Dateiinhalte
 * Der Kopf nennt Name und die Dateien (relativer Pfad + Länge) in der Reihenfolge, in der ihre
 * Bytes danach folgen. Ein Archiv ist also nur der Notizbuch-Ordner, aneinandergehängt.
 */

const MAGIC = Buffer.from('PROJECTNOTES1\n')
const gunzipAsync = promisify(gunzip)

interface Header {
  format: 'project-notes'
  v: 1
  kind: 'notebook'
  name: string
  files: { path: string; size: number }[]
}

async function listFiles(root: string, dir = ''): Promise<{ path: string; size: number }[]> {
  const out: { path: string; size: number }[] = []
  for (const entry of await fs.readdir(join(root, dir), { withFileTypes: true })) {
    const rel = dir ? `${dir}/${entry.name}` : entry.name
    if (entry.isDirectory()) {
      if (entry.name !== '.trash') out.push(...(await listFiles(root, rel)))
    } else if (entry.isFile()) {
      if (entry.name.endsWith(PLACEHOLDER_SUFFIX)) {
        throw new Error('Das Notizbuch enthält Nextcloud-Dateien, die noch nicht heruntergeladen sind. Warte bitte, bis alles synchronisiert ist.')
      }
      out.push({ path: rel, size: (await fs.stat(join(root, rel))).size })
    }
  }
  return out
}

/** Schreibt ein Notizbuch (Vault-Pfad) als .projectnotes-Datei. */
export async function exportNotebook(notebookPath: string, destFile: string): Promise<void> {
  const root = vault.absPath(notebookPath)
  const files = await listFiles(root)
  const header = Buffer.from(
    JSON.stringify({ format: 'project-notes', v: 1, kind: 'notebook', name: basename(root), files } satisfies Header)
  )
  const length = Buffer.alloc(4)
  length.writeUInt32BE(header.length)

  const gz = createGzip()
  const out = createWriteStream(destFile)
  gz.pipe(out)
  const failed = new Promise<never>((_, reject) => {
    gz.on('error', reject)
    out.on('error', reject)
  })
  const write = async (chunk: Buffer): Promise<void> => {
    if (!gz.write(chunk)) await Promise.race([once(gz, 'drain'), failed])
  }

  await Promise.race([
    (async () => {
      await write(MAGIC)
      await write(length)
      await write(header)
      for (const f of files) {
        const data = await fs.readFile(join(root, f.path))
        if (data.length !== f.size) throw new Error(`Eine Datei hat sich während des Exports geändert: ${f.path}`)
        await write(data)
      }
      gz.end()
      await once(out, 'finish')
    })(),
    failed
  ])
}

/** Legt den Inhalt einer .projectnotes-Datei als neues Notizbuch im Speicherort an. */
export async function importNotebook(file: string, spaceId: string): Promise<string> {
  let data: Buffer
  try {
    data = await gunzipAsync(await fs.readFile(file))
  } catch {
    throw new Error('Das ist keine gültige .projectnotes-Datei.')
  }
  if (!data.subarray(0, MAGIC.length).equals(MAGIC)) throw new Error('Das ist keine gültige .projectnotes-Datei.')

  let pos = MAGIC.length
  const headerLength = data.readUInt32BE(pos)
  pos += 4
  const header = JSON.parse(data.subarray(pos, pos + headerLength).toString('utf8')) as Header
  pos += headerLength
  if (header.format !== 'project-notes' || header.kind !== 'notebook' || !Array.isArray(header.files)) {
    throw new Error('Unbekanntes Archivformat.')
  }

  const notebookPath = await vault.createNotebook(String(header.name || 'Importiert'), spaceId)
  const root = vault.absPath(notebookPath)
  try {
    for (const f of header.files) {
      const rel = normalize(String(f.path))
      const target = resolve(root, rel)
      // Archive stammen von Fremden: nichts darf aus dem neuen Notizbuch ausbrechen.
      if (isAbsolute(rel) || rel.startsWith('..') || !target.startsWith(root + sep)) {
        throw new Error(`Ungültiger Pfad im Archiv: ${f.path}`)
      }
      if (!Number.isInteger(f.size) || f.size < 0 || pos + f.size > data.length) {
        throw new Error('Das Archiv ist beschädigt.')
      }
      await fs.mkdir(resolve(target, '..'), { recursive: true })
      await fs.writeFile(target, data.subarray(pos, pos + f.size))
      pos += f.size
    }
  } catch (err) {
    await fs.rm(root, { recursive: true, force: true }).catch(() => undefined)
    throw err
  }
  return notebookPath
}
