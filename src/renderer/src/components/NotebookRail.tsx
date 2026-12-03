import { Fragment, useEffect, useRef, useState } from 'react'
import type { NotebookNode, SectionNode, SpaceInfo } from '@shared/types.js'
import { flattenSections } from '@shared/tree.js'
import { useStore } from '../store.js'
import { InlineRename } from './InlineRename.js'
import { reorder } from '../util/reorder.js'
import { exportPdf } from '../util/exportPdf.js'
import { cleanError } from '../util/errors.js'
import { ContextMenu, type MenuState } from './ContextMenu.js'
import { FolderIcon, NotebookIcon, PageIcon, PlusIcon, SectionIcon, TrashIcon } from './icons.js'

/** Einrückung je Verschachtelungsebene — nur echte Unterordnung darf die Kante verschieben. */
const INDENT_PER_LEVEL = 14

/** Alle Ordner über einem Pfad: „A/B/C“ → [„A“, „A/B“]. */
function ancestorsOf(path: string): string[] {
  const parts = path.split('/')
  return parts.slice(0, -1).map((_, i) => parts.slice(0, i + 1).join('/'))
}

/** Auch für Abschnitte im Menü — ein gemeinsames Set, damit beide Ebenen gleich aussehen. */
const COLORS = [
  '#e11d48', '#f59e0b', '#16a34a', '#0891b2', '#2563eb', '#7c3aed', '#db2777', '#64748b',
  '#ea580c', '#65a30d', '#0d9488', '#0284c7', '#4f46e5', '#c026d3', '#92400e', '#1e293b'
]

/**
 * Linke Spalte: Notizbücher und ihre Abschnitte. Die beiden Ebenen sind bewusst unterschiedlich
 * gebaut, damit man nie rätseln muss, was gerade was ist: ein Notizbuch ist eine breite Zeile mit
 * Buch-Symbol und farbigem Rücken; ein Abschnitt steht eingerückt in einem abgesetzten Block
 * darunter, mit Register-Symbol und farbigem Reiter. Abschnitte dürfen ineinander liegen; eine
 * Gruppe zeigt ein Ordnersymbol und einen Pfeil zum Auf- und Zuklappen, ihre Kinder stehen eine
 * Stufe weiter rechts. Zählerchen und Mülleimer sind absichtlich weg — der Platz gehört dem
 * Namen, alles Seltene steckt im Kontextmenü.
 */
export function NotebookRail({ onCollapse }: { onCollapse?: () => void }): React.ReactElement {
  const tree = useStore((s) => s.tree)
  const spaces = useStore((s) => s.spaces)
  const addSpace = useStore((s) => s.addSpace)
  const renameSpace = useStore((s) => s.renameSpace)
  const removeSpace = useStore((s) => s.removeSpace)
  const refreshTree = useStore((s) => s.refreshTree)
  const activeNotebook = useStore((s) => s.activeNotebook)
  const activeSection = useStore((s) => s.activeSection)
  const setActiveNotebook = useStore((s) => s.setActiveNotebook)
  const setActiveSection = useStore((s) => s.setActiveSection)
  const openPage = useStore((s) => s.openPage)
  const movePage = useStore((s) => s.movePage)
  const moveNotebook = useStore((s) => s.moveNotebook)
  const setNotice = useStore((s) => s.setNotice)
  const setJustCreatedPage = useStore((s) => s.setJustCreatedPage)

  const [expanded, setExpanded] = useState<Set<string>>(new Set())
  const [renaming, setRenaming] = useState<string | null>(null)
  const [renamingSpace, setRenamingSpace] = useState<string | null>(null)
  /** Speicherorte sind standardmässig offen; hier stehen nur die eingeklappten. */
  const [collapsedSpaces, setCollapsedSpaces] = useState<Set<string>>(new Set())
  const [menu, setMenu] = useState<MenuState | null>(null)
  const [dragOverNb, setDragOverNb] = useState<string | null>(null)
  const [dragOverSec, setDragOverSec] = useState<string | null>(null)
  const [dragOverSpace, setDragOverSpace] = useState<string | null>(null)
  const dragNb = useRef<string | null>(null)
  const dragSec = useRef<string | null>(null)

  // Erstes Notizbuch/Abschnitt vorauswählen, sonst bliebe die Navigation beim ersten Laden leer.
  useEffect(() => {
    if (!tree?.notebooks.length) return
    if (!tree.notebooks.some((nb) => nb.path === activeNotebook)) {
      setActiveNotebook(tree.notebooks[0].path)
    }
  }, [tree, activeNotebook, setActiveNotebook])

  // Das aktive Notizbuch bleibt immer sichtbar aufgeklappt.
  useEffect(() => {
    if (!activeNotebook) return
    setExpanded((prev) => (prev.has(activeNotebook) ? prev : new Set(prev).add(activeNotebook)))
    // Ein Notizbuch in einem eingeklappten Speicherort soll sichtbar werden, wenn es aktiv ist.
    const spaceId = activeNotebook.split('/')[0]
    setCollapsedSpaces((prev) => {
      if (!prev.has(spaceId)) return prev
      const next = new Set(prev)
      next.delete(spaceId)
      return next
    })
  }, [activeNotebook])

  const toggleSpace = (id: string): void => {
    setCollapsedSpaces((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  useEffect(() => {
    const notebook = tree?.notebooks.find((nb) => nb.path === activeNotebook) ?? null
    if (!notebook) return
    const flat = flattenSections(notebook.sections)
    if (activeSection && flat.some((f) => f.section.path === activeSection)) return
    setActiveSection(flat[0]?.section.path ?? null)
  }, [tree, activeNotebook, activeSection, setActiveSection])

  // Ein Abschnitt tief in einer Gruppe wäre sonst unsichtbar ausgewählt.
  useEffect(() => {
    if (!activeSection) return
    setExpanded((prev) => {
      const missing = ancestorsOf(activeSection).filter((p) => !prev.has(p))
      if (!missing.length) return prev
      const next = new Set(prev)
      missing.forEach((p) => next.add(p))
      return next
    })
  }, [activeSection])

  const toggleExpand = (path: string): void => {
    setExpanded((prev) => {
      const next = new Set(prev)
      if (next.has(path)) next.delete(path)
      else next.add(path)
      return next
    })
  }

  const selectNotebook = (path: string): void => {
    setActiveNotebook(path)
    setExpanded((prev) => (prev.has(path) ? prev : new Set(prev).add(path)))
  }

  /** Ohne Speicherort landet das Notizbuch im ersten erreichbaren — die Gruppe zeigt, wo es liegt. */
  const addNotebook = async (spaceId?: string): Promise<void> => {
    const target = spaceId ?? spaces.find((sp) => sp.available)?.id
    if (!target) return
    const path = await window.notes.createNotebook('Neues Notizbuch', target)
    setCollapsedSpaces((prev) => {
      if (!prev.has(target)) return prev
      const next = new Set(prev)
      next.delete(target)
      return next
    })
    await refreshTree()
    selectNotebook(path)
    setRenaming(path)
  }

  /** `parentPath` ist das Notizbuch oder — bei einer Untergruppe — der Abschnitt darüber. */
  const addSection = async (parentPath: string, notebookPath: string): Promise<void> => {
    const path = await window.notes.createSection(parentPath, 'Neuer Abschnitt')
    await refreshTree()
    setActiveNotebook(notebookPath)
    setExpanded((prev) => new Set(prev).add(parentPath))
    setActiveSection(path)
    setRenaming(path)
  }

  const addPage = async (sectionPath: string): Promise<void> => {
    const file = await window.notes.createPage(sectionPath, 'Neue Seite')
    await refreshTree()
    await openPage(file)
    // Öffnet in der Seitenliste einmalig das Namensfeld — wie bei einem neuen Abschnitt.
    setJustCreatedPage(file)
  }

  const rename = async (path: string, name: string | null): Promise<void> => {
    setRenaming(null)
    if (!name) return
    await window.notes.renameEntry(path, name)
    await refreshTree()
  }

  const trash = async (path: string, label: string, isNotebook: boolean): Promise<void> => {
    if (!confirm(`„${label}“ in den Papierkorb verschieben?`)) return
    await window.notes.trashEntry(path)
    if (isNotebook && activeNotebook === path) setActiveNotebook(null)
    if (!isNotebook && activeSection === path) setActiveSection(null)
    await refreshTree()
  }

  const setColor = async (path: string, color: string | null): Promise<void> => {
    await window.notes.setColor(path, color)
    await refreshTree()
  }

  /** Innerhalb eines Speicherorts ordnet der Zug um; auf ein Notizbuch eines anderen Speicherorts
   *  verschiebt er das Notizbuch dorthin. */
  const dropNotebook = async (targetPath: string): Promise<void> => {
    setDragOverNb(null)
    setDragOverSpace(null)
    const from = dragNb.current
    dragNb.current = null
    if (!from || !tree) return
    const target = tree.notebooks.find((nb) => nb.path === targetPath)
    const source = tree.notebooks.find((nb) => nb.path === from)
    if (!target || !source) return
    if (target.spaceId !== source.spaceId) {
      await moveNotebook(from, target.spaceId)
      return
    }
    const siblings = tree.notebooks.filter((nb) => nb.spaceId === target.spaceId).map((nb) => nb.path)
    await reorder(target.spaceId, siblings, from, targetPath)
    await refreshTree()
  }

  /** Ein Notizbuch auf einen (anderen) Speicherort fallen lassen. */
  const dropNotebookOnSpace = async (spaceId: string): Promise<void> => {
    setDragOverSpace(null)
    setDragOverNb(null)
    const from = dragNb.current
    dragNb.current = null
    if (!from || !tree) return
    const source = tree.notebooks.find((nb) => nb.path === from)
    if (!source || source.spaceId === spaceId) return
    await moveNotebook(from, spaceId)
  }

  /** Nur ein Notizbuch aus einem *anderen* Speicherort darf auf diesen Speicherort fallen. */
  const canDropOnSpace = (spaceId: string): boolean => {
    const from = dragNb.current
    if (!from || !tree) return false
    const source = tree.notebooks.find((nb) => nb.path === from)
    return !!source && source.spaceId !== spaceId
  }

  const exportNotebookFile = async (path: string): Promise<void> => {
    try {
      setNotice('Notizbuch wird exportiert …')
      const saved = await window.notes.exportNotebook(path)
      setNotice(saved ? `Exportiert: ${saved}` : null)
    } catch (err) {
      setNotice(`Export fehlgeschlagen: ${cleanError(err)}`)
    }
  }

  const importNotebookFile = async (spaceId: string): Promise<void> => {
    try {
      const created = await window.notes.importNotebook(spaceId)
      if (!created) return
      await refreshTree()
      setActiveNotebook(created)
      setNotice(`Notizbuch „${created.split('/').at(-1)}“ importiert.`)
    } catch (err) {
      setNotice(`Import fehlgeschlagen: ${cleanError(err)}`)
    }
  }

  const renameSpaceNow = async (id: string, name: string | null): Promise<void> => {
    setRenamingSpace(null)
    if (!name) return
    await renameSpace(id, name)
  }

  /** Nimmt den Speicherort nur aus der Liste. Die Dateien bleiben im Ordner. */
  const removeSpaceNow = async (sp: SpaceInfo): Promise<void> => {
    if (!confirm(`„${sp.name}“ aus der Liste entfernen?\n\nDie Notizen bleiben im Ordner ${sp.path} liegen.`)) return
    await removeSpace(sp.id)
  }

  const spaceMenu = (e: React.MouseEvent, sp: SpaceInfo): void => {
    e.preventDefault()
    e.stopPropagation()
    const entries: MenuState['entries'] = []
    if (sp.available) {
      entries.push({
        kind: 'item',
        label: 'Neues Notizbuch hier',
        icon: <PlusIcon size={14} />,
        onSelect: () => void addNotebook(sp.id)
      })
      entries.push({
        kind: 'item',
        label: 'Notizbuch importieren (.projectnotes) …',
        onSelect: () => void importNotebookFile(sp.id)
      })
    }
    entries.push(
      { kind: 'item', label: 'Umbenennen', onSelect: () => setRenamingSpace(sp.id) },
      { kind: 'sep' },
      {
        kind: 'item',
        label: 'Aus der Liste entfernen',
        icon: <TrashIcon size={14} />,
        danger: true,
        onSelect: () => void removeSpaceNow(sp)
      }
    )
    setMenu({ x: e.clientX, y: e.clientY, title: sp.name, entries })
  }

  const dropSection = async (notebookPath: string, sections: string[], targetPath: string): Promise<void> => {
    setDragOverSec(null)
    const from = dragSec.current
    dragSec.current = null
    if (!from) return
    await reorder(notebookPath, sections, from, targetPath)
    await refreshTree()
  }

  /** Eine aus der Seitenliste hierher gezogene Seite in diesen Abschnitt verschieben — auch aus
   *  einem anderen Notizbuch, die Ordnerstruktur macht da keinen Unterschied. */
  const dropPageOnSection = async (e: React.DragEvent, targetSectionPath: string): Promise<void> => {
    setDragOverSec(null)
    const file = e.dataTransfer.getData('application/x-note-page')
    if (!file) return
    const sourceSection = file.split('/').slice(0, -1).join('/')
    if (sourceSection === targetSectionPath) return
    await movePage(file, targetSectionPath)
  }

  const notebookMenu = (
    e: React.MouseEvent,
    nb: { path: string; name: string; color?: string }
  ): void => {
    e.preventDefault()
    e.stopPropagation()
    selectNotebook(nb.path)
    setMenu({
      x: e.clientX,
      y: e.clientY,
      title: nb.name,
      entries: [
        { kind: 'item', label: 'Neuer Abschnitt', icon: <PlusIcon size={14} />, onSelect: () => void addSection(nb.path, nb.path) },
        { kind: 'item', label: 'Umbenennen', onSelect: () => setRenaming(nb.path) },
        { kind: 'colors', label: 'Farbe', current: nb.color, colors: COLORS, onPick: (c) => void setColor(nb.path, c) },
        { kind: 'sep' },
        { kind: 'item', label: 'Als PDF exportieren …', onSelect: () => void exportPdf({ kind: 'notebook', path: nb.path, name: nb.name }) },
        { kind: 'item', label: 'Als .projectnotes exportieren …', onSelect: () => void exportNotebookFile(nb.path) },
        { kind: 'sep' },
        {
          kind: 'item',
          label: 'In den Papierkorb',
          icon: <TrashIcon size={14} />,
          danger: true,
          onSelect: () => void trash(nb.path, nb.name, true)
        }
      ]
    })
  }

  const sectionMenu = (
    e: React.MouseEvent,
    notebookPath: string,
    sec: { path: string; name: string; color?: string }
  ): void => {
    e.preventDefault()
    e.stopPropagation()
    setActiveNotebook(notebookPath)
    setActiveSection(sec.path)
    setMenu({
      x: e.clientX,
      y: e.clientY,
      title: sec.name,
      entries: [
        { kind: 'item', label: 'Neue Seite', icon: <PageIcon size={14} />, onSelect: () => void addPage(sec.path) },
        {
          kind: 'item',
          label: 'Neuer Unterabschnitt',
          icon: <FolderIcon size={14} />,
          onSelect: () => void addSection(sec.path, notebookPath)
        },
        { kind: 'item', label: 'Umbenennen', onSelect: () => setRenaming(sec.path) },
        { kind: 'colors', label: 'Farbe', current: sec.color, colors: COLORS, onPick: (c) => void setColor(sec.path, c) },
        { kind: 'sep' },
        { kind: 'item', label: 'Als PDF exportieren …', onSelect: () => void exportPdf({ kind: 'section', path: sec.path, name: sec.name }) },
        { kind: 'sep' },
        {
          kind: 'item',
          label: 'In den Papierkorb',
          icon: <TrashIcon size={14} />,
          danger: true,
          onSelect: () => void trash(sec.path, sec.name, false)
        }
      ]
    })
  }

  /**
   * Zeichnet eine Ebene Abschnitte und ihre Untergruppen. Bewusst eine Funktion und keine eigene
   * Komponente: so bleiben Umbenennen-, Menü- und Ziehzustand ein einziger Satz Closures, und
   * die Zeilen behalten beim Auf- und Zuklappen ihren Platz.
   *
   * `parentPath` trägt die Reihenfolge (Notizbuch oder Abschnitt darüber); gezogen wird deshalb
   * nur innerhalb derselben Ebene — ein Zug in eine andere Gruppe wäre ein Verschieben, und das
   * soll später bewusst über ein eigenes Kommando laufen.
   */
  const sectionRows = (
    notebookPath: string,
    parentPath: string,
    siblings: SectionNode[],
    inheritedColor: string,
    depth: number
  ): React.ReactElement[] =>
    siblings.map((sec) => {
      const hasChildren = sec.sections.length > 0
      const openSec = expanded.has(sec.path)
      const secColor = sec.color ?? inheritedColor
      return (
        <Fragment key={sec.path}>
          <div
            className={`section-row${sec.path === activeSection ? ' is-current' : ''}${
              dragOverSec === sec.path ? ' is-drag-over' : ''
            }`}
            style={{ '--sec-indent': `${depth * INDENT_PER_LEVEL}px` } as React.CSSProperties}
            draggable={renaming !== sec.path}
            onDragStart={() => {
              dragSec.current = sec.path
            }}
            onDragOver={(e) => {
              e.preventDefault()
              if (dragOverSec !== sec.path) setDragOverSec(sec.path)
            }}
            onDragLeave={() => setDragOverSec((d) => (d === sec.path ? null : d))}
            onDrop={(e) => {
              e.preventDefault()
              if (e.dataTransfer.types.includes('application/x-note-page')) {
                void dropPageOnSection(e, sec.path)
                return
              }
              void dropSection(
                parentPath,
                siblings.map((sib) => sib.path),
                sec.path
              )
            }}
            onDragEnd={() => {
              dragSec.current = null
              setDragOverSec(null)
            }}
            onClick={() => {
              setActiveNotebook(notebookPath)
              setActiveSection(sec.path)
            }}
            onContextMenu={(e) => sectionMenu(e, notebookPath, sec)}
            title={
              hasChildren
                ? `Abschnittsgruppe „${sec.name}“. Rechtsklick für Unterabschnitt, Farbe und Umbenennen`
                : `Abschnitt „${sec.name}“. Rechtsklick für Farbe, Umbenennen und Papierkorb`
            }
          >
            <span className="section-tab" style={{ background: secColor }} />
            {hasChildren ? (
              <button
                className="section-twisty"
                onClick={(e) => {
                  e.stopPropagation()
                  toggleExpand(sec.path)
                }}
                title={openSec ? 'Einklappen' : 'Aufklappen'}
              >
                {openSec ? '▾' : '▸'}
              </button>
            ) : (
              /* Leerer Platzhalter: alle Namen einer Ebene stehen dadurch auf derselben Kante. */
              <span className="section-twisty is-empty" />
            )}
            <span className="section-icon">
              {hasChildren ? <FolderIcon size={15} /> : <SectionIcon size={15} />}
            </span>
            {renaming === sec.path ? (
              <InlineRename initial={sec.name} onDone={(n) => void rename(sec.path, n)} />
            ) : (
              <span className="section-name" onDoubleClick={() => setRenaming(sec.path)}>
                {sec.name}
              </span>
            )}
          </div>
          {hasChildren && openSec && sectionRows(notebookPath, sec.path, sec.sections, secColor, depth + 1)}
        </Fragment>
      )
    })

  /** Eine Notizbuch-Zeile samt aufgeklappter Abschnitte. */
  const notebookRow = (nb: NotebookNode): React.ReactElement => {
    const open = expanded.has(nb.path)
    const color = nb.color ?? '#94a3b8'
    return (
      <div key={nb.path} className={`nb-group${nb.path === activeNotebook ? ' is-active' : ''}`}>
        <div
          className={`nb-row${nb.path === activeNotebook ? ' is-active' : ''}${
            dragOverNb === nb.path ? ' is-drag-over' : ''
          }`}
          draggable={renaming !== nb.path}
          onDragStart={() => {
            dragNb.current = nb.path
          }}
          onDragOver={(e) => {
            e.preventDefault()
            if (dragOverNb !== nb.path) setDragOverNb(nb.path)
          }}
          onDragLeave={() => setDragOverNb((d) => (d === nb.path ? null : d))}
          onDrop={(e) => {
            e.preventDefault()
            e.stopPropagation()
            void dropNotebook(nb.path)
          }}
          onDragEnd={() => {
            dragNb.current = null
            setDragOverNb(null)
            setDragOverSpace(null)
          }}
          onClick={() => selectNotebook(nb.path)}
          onContextMenu={(e) => notebookMenu(e, nb)}
          title={`Notizbuch „${nb.name}“. Rechtsklick für Farbe, Umbenennen und Papierkorb`}
        >
          <span className="nb-spine" style={{ background: color }} />
          <button
            className="nb-twisty"
            onClick={(e) => {
              e.stopPropagation()
              toggleExpand(nb.path)
            }}
            title={open ? 'Einklappen' : 'Aufklappen'}
          >
            {open ? '▾' : '▸'}
          </button>
          <span className="nb-icon" style={{ color }}>
            <NotebookIcon size={17} />
          </span>
          {renaming === nb.path ? (
            <InlineRename initial={nb.name} onDone={(n) => void rename(nb.path, n)} />
          ) : (
            <span className="nb-name" onDoubleClick={() => setRenaming(nb.path)}>
              {nb.name}
            </span>
          )}
        </div>

        {open && (
          <div className="nb-sections">
            {nb.sections.length === 0 && <div className="nb-sections-empty">noch keine</div>}
            {sectionRows(nb.path, nb.path, nb.sections, color, 0)}
            <button className="section-add" onClick={() => void addSection(nb.path, nb.path)}>
              <PlusIcon size={13} />
              <span>Abschnitt</span>
            </button>
          </div>
        )}
      </div>
    )
  }

  if (!spaces.length) {
    return (
      <aside className="nav-notebooks">
        <div className="sidebar-empty">
          <p>Noch kein Speicherort eingerichtet.</p>
          <button className="primary" onClick={() => void addSpace()}>
            Ordner hinzufügen
          </button>
          <p className="hint">
            Tipp: Nimm einen Ordner in deiner Nextcloud, dann wird alles automatisch synchronisiert.
            Du kannst auch mehrere Orte einrichten, z. B. Nextcloud und Firmenserver.
          </p>
        </div>
      </aside>
    )
  }

  return (
    <aside className="nav-notebooks">
      <div className="nav-header">
        <span className="nav-kicker">Notizbücher</span>
        {onCollapse && (
          <button className="pane-collapse-btn" onClick={onCollapse} title="Notizbücher einklappen">
            «
          </button>
        )}
      </div>

      <div
        className="nb-list"
        onContextMenu={(e) => {
          e.preventDefault()
          setMenu({
            x: e.clientX,
            y: e.clientY,
            entries: [
              { kind: 'item', label: 'Neues Notizbuch', icon: <PlusIcon size={14} />, onSelect: () => void addNotebook() }
            ]
          })
        }}
      >
        {spaces.map((sp) => {
          const notebooks = tree?.notebooks.filter((nb) => nb.spaceId === sp.id) ?? []
          const open = !collapsedSpaces.has(sp.id)
          return (
            <div
              key={sp.id}
              className={`space-group${sp.available ? '' : ' is-missing'}${
                dragOverSpace === sp.id ? ' is-drag-over' : ''
              }`}
              onDragOver={(e) => {
                if (!sp.available || !canDropOnSpace(sp.id)) return
                e.preventDefault()
                if (dragOverSpace !== sp.id) setDragOverSpace(sp.id)
              }}
              onDragLeave={(e) => {
                // Nur wenn der Zeiger die Gruppe wirklich verlässt, nicht beim Wechsel zwischen Kindern.
                if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                  setDragOverSpace((d) => (d === sp.id ? null : d))
                }
              }}
              onDrop={(e) => {
                if (!sp.available || !canDropOnSpace(sp.id)) return
                e.preventDefault()
                void dropNotebookOnSpace(sp.id)
              }}
            >
              <div
                className="space-head"
                title={`Speicherort „${sp.name}“ (${sp.path})`}
                onContextMenu={(e) => spaceMenu(e, sp)}
              >
                <button
                  className="space-twisty"
                  onClick={() => toggleSpace(sp.id)}
                  title={open ? 'Einklappen' : 'Aufklappen'}
                >
                  {open ? '▾' : '▸'}
                </button>
                <span className="space-icon">
                  <FolderIcon size={14} />
                </span>
                {renamingSpace === sp.id ? (
                  <InlineRename initial={sp.name} onDone={(n) => void renameSpaceNow(sp.id, n)} />
                ) : (
                  <span className="space-name" onDoubleClick={() => setRenamingSpace(sp.id)}>
                    {sp.name}
                  </span>
                )}
                {!sp.available && <span className="space-missing">nicht erreichbar</span>}
              </div>
              {sp.available && open && notebooks.map((nb) => notebookRow(nb))}
              {sp.available && open && notebooks.length === 0 && (
                <div className="space-empty">noch kein Notizbuch</div>
              )}
            </div>
          )
        })}
      </div>

      <div className="pane-footer">
        <button className="pane-add" onClick={() => void addNotebook()} title="Im ersten erreichbaren Speicherort">
          <PlusIcon size={15} />
          <span>Notizbuch</span>
        </button>
      </div>

      {menu && <ContextMenu state={menu} onClose={() => setMenu(null)} />}
    </aside>
  )
}
