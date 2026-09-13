import type { FileElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { FILE_BOX } from '../util/elements.js'
import { startGroupDrag } from '../util/groupDrag.js'
import { PaperclipIcon } from './icons.js'

interface Props {
  el: FileElement
  sectionPath: string
  selected: boolean
  zoom: number
}

function extensionOf(name: string): string {
  const dot = name.lastIndexOf('.')
  return dot > 0 ? name.slice(dot + 1).toUpperCase().slice(0, 5) : 'DATEI'
}

/**
 * Anlagen kommen mit dem Vault über die Synchronisierung — eine Datei, die beim Öffnen
 * ausgeführt würde, soll nicht ein Doppelklick weit weg sein. Für alles Harmlose (PDF, Zip,
 * Tabelle) fragt nichts nach.
 */
const RISKY = new Set([
  'exe', 'msi', 'bat', 'cmd', 'com', 'scr', 'ps1', 'sh', 'bash', 'run', 'bin',
  'desktop', 'appimage', 'jar', 'js', 'vbs', 'py', 'pl'
])

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  const units = ['KB', 'MB', 'GB']
  let value = bytes / 1024
  let unit = 0
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024
    unit++
  }
  return `${value.toFixed(value < 10 ? 1 : 0).replace('.', ',')} ${units[unit]}`
}

/**
 * Anlage: eine Datei, die sich nicht auf die Seite drucken lässt. Sie liegt als Kachel auf der
 * Seite, wird wie jedes andere Element verschoben und öffnet sich per Doppelklick im Programm
 * des Systems — die Bytes selbst liegen im Vault und wandern mit der Nextcloud-Synchronisierung.
 */
export function FileBlock({ el, sectionPath, selected, zoom }: Props): React.ReactElement {
  const selection = useStore((s) => s.selection)
  const setSelection = useStore((s) => s.setSelection)
  const setNotice = useStore((s) => s.setNotice)

  const drag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    if (!selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, zoom)
  }

  const open = async (): Promise<void> => {
    const ext = extensionOf(el.name).toLowerCase()
    if (RISKY.has(ext) && !window.confirm(`„${el.name}“ ist eine ausführbare Datei. Trotzdem öffnen?`)) {
      return
    }
    const error = await window.notes.openAsset(sectionPath, el.asset)
    if (error) setNotice(`„${el.name}“ liess sich nicht öffnen: ${error}`)
  }

  return (
    <div
      className={`file-block${selected ? ' is-selected' : ''}`}
      style={{ left: el.x, top: el.y, width: FILE_BOX.w, height: FILE_BOX.h, zIndex: el.z }}
      data-el-id={el.id}
      onPointerDown={drag}
      onDoubleClick={() => void open()}
      title={`${el.name} — Doppelklick öffnet die Datei`}
    >
      <span className="file-icon">
        <PaperclipIcon size={18} />
      </span>
      <span className="file-text">
        <span className="file-name">{el.name}</span>
        <span className="file-meta">
          {extensionOf(el.name)} · {formatSize(el.size)}
        </span>
      </span>
    </div>
  )
}
