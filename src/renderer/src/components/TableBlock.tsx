import { useRef } from 'react'
import { ulid } from 'ulid'
import type { TableElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { sanitizeHtml } from '../util/sanitize.js'
import { startGroupDrag } from '../util/groupDrag.js'

interface Props {
  el: TableElement
  selected: boolean
  zoom: number
}

const MIN_COL = 60
const DEFAULT_COL = 120

export function TableBlock({ el, selected, zoom }: Props): React.ReactElement {
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const selection = useStore((s) => s.selection)
  const setSelection = useStore((s) => s.setSelection)
  const cellTimer = useRef<ReturnType<typeof setTimeout> | null>(null)

  const startDrag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen') return
    e.stopPropagation()
    if (!selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, zoom)
  }

  const startColResize = (e: React.PointerEvent, col: number): void => {
    if (e.pointerType === 'pen') return
    e.stopPropagation()
    const before = { colWidths: el.colWidths }
    const startW = el.colWidths[col]
    const originX = e.clientX
    let latest = before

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

  const commitCell = (row: number, col: number, html: string): void => {
    const before = { rows: el.rows }
    const nextRows = el.rows.map((r, ri) => (ri === row ? r.map((c, ci) => (ci === col ? html : c)) : r))
    if (JSON.stringify(nextRows) === JSON.stringify(before.rows)) return
    commit([{ t: 'updEl', id: el.id, before, after: { rows: nextRows } }])
  }

  const onCellInput = (row: number, col: number, node: HTMLElement): void => {
    if (cellTimer.current) clearTimeout(cellTimer.current)
    cellTimer.current = setTimeout(() => {
      const nextRows = el.rows.map((r, ri) =>
        ri === row ? r.map((c, ci) => (ci === col ? sanitizeHtml(node.innerHTML) : c)) : r
      )
      patchEl(el.id, { rows: nextRows })
    }, 400)
  }

  const onCellBlur = (row: number, col: number, node: HTMLElement): void => {
    if (cellTimer.current) clearTimeout(cellTimer.current)
    commitCell(row, col, sanitizeHtml(node.innerHTML))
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
        if (!selection.includes(el.id)) setSelection([el.id])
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
                  <div
                    className="table-block-cell-body"
                    contentEditable
                    suppressContentEditableWarning
                    dangerouslySetInnerHTML={{ __html: sanitizeHtml(cell) }}
                    onInput={(e) => onCellInput(ri, ci, e.currentTarget)}
                    onBlur={(e) => onCellBlur(ri, ci, e.currentTarget)}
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
        <button className="ghost small" onPointerDown={(e) => e.preventDefault()} onClick={addRow} title="Zeile hinzufügen">
          + Zeile
        </button>
        <button className="ghost small" onPointerDown={(e) => e.preventDefault()} onClick={removeRow} title="Letzte Zeile entfernen">
          − Zeile
        </button>
        <button className="ghost small" onPointerDown={(e) => e.preventDefault()} onClick={addCol} title="Spalte hinzufügen">
          + Spalte
        </button>
        <button className="ghost small" onPointerDown={(e) => e.preventDefault()} onClick={removeCol} title="Letzte Spalte entfernen">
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
