import { useEffect, useLayoutEffect, useRef } from 'react'
import { ulid } from 'ulid'
import type { TableElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { sanitizeHtml } from '../util/sanitize.js'
import { startGroupDrag } from '../util/groupDrag.js'

interface Props {
  el: TableElement
  selected: boolean
}

const MIN_COL = 60
const DEFAULT_COL = 120

interface CellProps {
  row: number
  col: number
  html: string
  onInput: (row: number, col: number, html: string) => void
  onCommit: (row: number, col: number, before: string, after: string) => void
}

/**
 * Eine Tabellenzelle wird – wie ein Textblock – unkontrolliert bearbeitet. Würde React den
 * Inhalt bei jedem Store-Update per dangerouslySetInnerHTML neu setzen, verlöre der Cursor
 * beim Autosave seine Position und das Tippen würde springen.
 */
function TableCell({ row, col, html, onInput, onCommit }: CellProps): React.ReactElement {
  const body = useRef<HTMLDivElement>(null)
  const snapshot = useRef(html)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)

  // Externe Änderungen (Undo, Laden, eine andere Zelle) übernehmen – aber nie in die Zelle
  // hineinschreiben, in der gerade getippt wird.
  useLayoutEffect(() => {
    const node = body.current
    if (!node || document.activeElement === node) return
    const safe = sanitizeHtml(html)
    if (node.innerHTML !== safe) node.innerHTML = safe
  }, [html])

  useEffect(() => {
    return () => {
      if (timer.current) clearTimeout(timer.current)
    }
  }, [])

  const onCellInput = (e: React.FormEvent<HTMLDivElement>): void => {
    const node = e.currentTarget
    if (timer.current) clearTimeout(timer.current)
    timer.current = setTimeout(() => onInput(row, col, sanitizeHtml(node.innerHTML)), 400)
  }

  const onBlur = (): void => {
    if (timer.current) clearTimeout(timer.current)
    const node = body.current
    if (!node) return
    onCommit(row, col, snapshot.current, sanitizeHtml(node.innerHTML))
  }

  return (
    <div
      ref={body}
      className="table-block-cell-body"
      contentEditable
      suppressContentEditableWarning
      spellCheck
      onFocus={() => {
        snapshot.current = body.current?.innerHTML ?? ''
      }}
      onInput={onCellInput}
      onBlur={onBlur}
    />
  )
}

export function TableBlock({ el, selected }: Props): React.ReactElement {
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const setSelection = useStore((s) => s.setSelection)

  const currentTable = (): TableElement | null => {
    const page = useStore.getState().page
    const found = page?.elements.find((e) => e.id === el.id)
    return found?.kind === 'table' ? found : null
  }

  const startDrag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen') return
    e.stopPropagation()
    if (!useStore.getState().selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, useStore.getState().viewport.zoom)
  }

  const startColResize = (e: React.PointerEvent, col: number): void => {
    if (e.pointerType === 'pen') return
    e.stopPropagation()
    const before = { colWidths: el.colWidths }
    const startW = el.colWidths[col]
    const originX = e.clientX
    let latest = before

    const zoom = useStore.getState().viewport.zoom

    const move = (ev: PointerEvent): void => {
      const w = Math.max(MIN_COL, startW + (ev.clientX - originX) / zoom)
      const next = [...el.colWidths]
      next[col] = Math.round(w)
      latest = { colWidths: next }
      patchEl(el.id, latest)
    }
    const up = (): void => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      if (latest.colWidths !== before.colWidths) {
        commit([{ t: 'updEl', id: el.id, before, after: latest }])
      }
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  /** rows mit einer geänderten Zelle – immer auf dem aktuellen Store-Stand, nicht auf dem
   *  Render-Stand, damit parallele Eingaben in anderen Zellen nicht überschrieben werden. */
  const withCell = (table: TableElement, row: number, col: number, html: string): string[][] =>
    table.rows.map((r, ri) => (ri === row ? r.map((c, ci) => (ci === col ? html : c)) : r))

  const onCellInput = (row: number, col: number, html: string): void => {
    const table = currentTable()
    if (!table || !table.rows[row] || table.rows[row][col] === undefined) return
    const rows = withCell(table, row, col, html)
    if (JSON.stringify(rows) === JSON.stringify(table.rows)) return
    patchEl(el.id, { rows })
  }

  const onCellCommit = (row: number, col: number, before: string, after: string): void => {
    const table = currentTable()
    if (!table || !table.rows[row] || table.rows[row][col] === undefined) return
    const beforeRows = withCell(table, row, col, before)
    const afterRows = withCell(table, row, col, after)
    if (JSON.stringify(beforeRows) === JSON.stringify(afterRows)) return
    commit([{ t: 'updEl', id: el.id, before: { rows: beforeRows }, after: { rows: afterRows } }])
  }

  const addRow = (): void => {
    const cols = el.colWidths.length
    commit([{ t: 'updEl', id: el.id, before: { rows: el.rows }, after: { rows: [...el.rows, Array(cols).fill('')] } }])
  }

  const removeRow = (): void => {
    if (el.rows.length <= 1) return
    commit([{ t: 'updEl', id: el.id, before: { rows: el.rows }, after: { rows: el.rows.slice(0, -1) } }])
  }

  const addCol = (): void => {
    commit([
      {
        t: 'updEl',
        id: el.id,
        before: { rows: el.rows, colWidths: el.colWidths },
        after: {
          rows: el.rows.map((r) => [...r, '']),
          colWidths: [...el.colWidths, DEFAULT_COL]
        }
      }
    ])
  }

  const removeCol = (): void => {
    if (el.colWidths.length <= 1) return
    commit([
      {
        t: 'updEl',
        id: el.id,
        before: { rows: el.rows, colWidths: el.colWidths },
        after: {
          rows: el.rows.map((r) => r.slice(0, -1)),
          colWidths: el.colWidths.slice(0, -1)
        }
      }
    ])
  }

  const totalWidth = el.colWidths.reduce((a, b) => a + b, 0)

  return (
    <div
      className={`table-block${selected ? ' is-selected' : ''}`}
      style={{ left: el.x, top: el.y, width: totalWidth, zIndex: el.z }}
      data-el-id={el.id}
      onPointerDown={() => {
        if (!useStore.getState().selection.includes(el.id)) setSelection([el.id])
      }}
    >
      <div className="table-block-handle" onPointerDown={startDrag} title="Verschieben" />

      <table className="table-block-grid" style={{ width: totalWidth }}>
        <colgroup>
          {el.colWidths.map((w, i) => (
            <col key={i} style={{ width: w }} />
          ))}
        </colgroup>
        <tbody>
          {el.rows.map((row, ri) => (
            <tr key={ri}>
              {row.map((cell, ci) => (
                <td key={ci} className="table-block-cell">
                  <TableCell
                    row={ri}
                    col={ci}
                    html={cell}
                    onInput={onCellInput}
                    onCommit={onCellCommit}
                  />
                  {ri === 0 && (
                    <div
                      className="table-block-col-resize"
                      onPointerDown={(e) => startColResize(e, ci)}
                      title="Spaltenbreite ändern"
                    />
                  )}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>

      <div className="table-block-controls">
        <button className="ghost small" onClick={addRow} title="Zeile hinzufügen">
          + Zeile
        </button>
        <button className="ghost small" onClick={removeRow} title="Letzte Zeile entfernen">
          − Zeile
        </button>
        <button className="ghost small" onClick={addCol} title="Spalte hinzufügen">
          + Spalte
        </button>
        <button className="ghost small" onClick={removeCol} title="Letzte Spalte entfernen">
          − Spalte
        </button>
      </div>
    </div>
  )
}

export function newTable(x: number, y: number, z: number, rows = 3, cols = 3): TableElement {
  return {
    kind: 'table',
    id: ulid(),
    x,
    y,
    z,
    colWidths: Array(cols).fill(DEFAULT_COL),
    rows: Array.from({ length: rows }, () => Array(cols).fill(''))
  }
}
