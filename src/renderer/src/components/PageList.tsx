import { exportPdf } from '../util/exportPdf.js'
import { useRef, useState } from 'react'
import { useStore } from '../store.js'
import { InlineRename } from './InlineRename.js'
import { reorder } from '../util/reorder.js'
import { ContextMenu, type MenuState } from './ContextMenu.js'
import { PlusIcon, TrashIcon } from './icons.js'
import { flattenSections } from '@shared/tree.js'

function formatDate(ms: number): string {
  const d = new Date(ms)
  const today = new Date()
  const sameDay = d.toDateString() === today.toDateString()
  return sameDay
    ? d.toLocaleTimeString('de-CH', { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleDateString('de-CH', { day: '2-digit', month: '2-digit' })
}

/** Zweite Spalte: Seiten des aktiven Abschnitts — reine Liste, kein Baum. */
export function PageList({ onCollapse }: { onCollapse?: () => void }): React.ReactElement {
  const tree = useStore((s) => s.tree)
  const activeSection = useStore((s) => s.activeSection)
  const currentFile = useStore((s) => s.currentFile)
  const openPage = useStore((s) => s.openPage)
  const refreshTree = useStore((s) => s.refreshTree)
  const justCreatedPage = useStore((s) => s.justCreatedPage)
  const setJustCreatedPage = useStore((s) => s.setJustCreatedPage)

  const [renaming, setRenaming] = useState<string | null>(null)
  const [menu, setMenu] = useState<MenuState | null>(null)
  const [dragOver, setDragOver] = useState<string | null>(null)
  const drag = useRef<string | null>(null)

  const section = tree?.notebooks
    .flatMap((nb) => flattenSections(nb.sections))
    .find((f) => f.section.path === activeSection)?.section

  const addPage = async (): Promise<void> => {
    if (!section) return
    const file = await window.notes.createPage(section.path, 'Neue Seite')
    // Direkt unter der gerade offenen Seite einfügen (wie bei OneNote); ohne offene Seite in
    // diesem Abschnitt bleibt die neue Seite am Ende.
    const order = section.pages.map((p) => p.file)
    const at = order.indexOf(currentFile ?? '')
    if (at >= 0) {
      order.splice(at + 1, 0, file)
      await window.notes.setOrder(
        section.path,
        order.map((f) => f.split('/').pop() as string)
      )
    }
    await refreshTree()
    await openPage(file)
    // Öffnet direkt das Namensfeld — wie beim Anlegen eines neuen Abschnitts.
    setJustCreatedPage(file)
  }

  const rename = async (path: string, name: string | null): Promise<void> => {
    setRenaming(null)
    if (justCreatedPage === path) setJustCreatedPage(null)
    if (!name) return
    const next = await window.notes.renameEntry(path, name)
    await refreshTree()
    if (currentFile === path) await openPage(next)
  }

  const pageMenu = (e: React.MouseEvent, p: { file: string; title: string }): void => {
    e.preventDefault()
    e.stopPropagation()
    setMenu({
      x: e.clientX,
      y: e.clientY,
      title: p.title,
      entries: [
        { kind: 'item', label: 'Umbenennen', onSelect: () => setRenaming(p.file) },
        { kind: 'item', label: 'Als PDF exportieren …', onSelect: () => void exportPdf({ kind: 'page', file: p.file, title: p.title }) },
        { kind: 'sep' },
        {
          kind: 'item',
          label: 'In den Papierkorb',
          icon: <TrashIcon size={14} />,
          danger: true,
          onSelect: () => void trash(p.file, p.title)
        }
      ]
    })
  }

  const trash = async (path: string, label: string): Promise<void> => {
    if (!confirm(`„${label}“ in den Papierkorb des Vaults verschieben?`)) return
    await window.notes.trashEntry(path)
    await refreshTree()
  }

  const onDrop = async (targetFile: string): Promise<void> => {
    setDragOver(null)
    const from = drag.current
    drag.current = null
    if (!from || !section) return
    await reorder(
      section.path,
      section.pages.map((p) => p.file),
      from,
      targetFile
    )
    await refreshTree()
  }

  const header = (
    <div className="nav-header">
      <div className="nav-header-text">
        <span className="nav-kicker">Seiten</span>
        <h4 className="nav-title">{section?.name ?? '—'}</h4>
      </div>
      {onCollapse && (
        <button className="pane-collapse-btn" onClick={onCollapse} title="Seiten einklappen">
          «
        </button>
      )}
    </div>
  )

  if (!section) {
    return (
      <aside className="nav-pages">
        {header}
        <div className="sidebar-empty small">
          <p>Kein Abschnitt ausgewählt.</p>
        </div>
      </aside>
    )
  }

  return (
    <aside className="nav-pages">
      {header}
      <div
        className="page-list"
        onContextMenu={(e) => {
          e.preventDefault()
          setMenu({
            x: e.clientX,
            y: e.clientY,
            entries: [{ kind: 'item', label: 'Neue Seite', icon: <PlusIcon size={14} />, onSelect: () => void addPage() }]
          })
        }}
      >
        {section.pages.length === 0 && <div className="sidebar-empty small">Noch keine Seite in diesem Abschnitt.</div>}
        {section.pages.map((p) => (
          <div
            key={p.file}
            className={`page-row${currentFile === p.file ? ' is-current' : ''}${dragOver === p.file ? ' is-drag-over' : ''}`}
            draggable={renaming !== p.file && justCreatedPage !== p.file}
            onDragStart={(e) => {
              drag.current = p.file
              // Eigener MIME-Typ, damit NotebookRail eine hierher gezogene Seite (Verschieben in
              // einen anderen Abschnitt) von einem internen Abschnitts-/Notizbuch-Zug unterscheiden
              // kann — die Umsortierung innerhalb dieser Liste braucht das nicht, läuft über `drag`.
              e.dataTransfer.setData('application/x-note-page', p.file)
            }}
            onDragOver={(e) => {
              e.preventDefault()
              if (dragOver !== p.file) setDragOver(p.file)
            }}
            onDragLeave={() => setDragOver((d) => (d === p.file ? null : d))}
            onDrop={(e) => {
              e.preventDefault()
              void onDrop(p.file)
            }}
            onDragEnd={() => {
              drag.current = null
              setDragOver(null)
            }}
            onContextMenu={(e) => pageMenu(e, p)}
            title={`„${p.title}“ — Rechtsklick für Umbenennen und Papierkorb`}
          >
            {renaming === p.file || justCreatedPage === p.file ? (
              <InlineRename initial={p.title} onDone={(n) => void rename(p.file, n)} />
            ) : (
              <div
                className="page-row-main"
                onClick={() => void openPage(p.file)}
                onDoubleClick={() => setRenaming(p.file)}
              >
                <span className="page-row-title">{p.title}</span>
                <span className="page-row-date">{formatDate(p.modified)}</span>
              </div>
            )}
          </div>
        ))}
      </div>

      <div className="pane-footer">
        <button className="pane-add" onClick={() => void addPage()}>
          <PlusIcon size={15} />
          <span>Seite</span>
        </button>
      </div>

      {menu && <ContextMenu state={menu} onClose={() => setMenu(null)} />}
    </aside>
  )
}
