import { useEffect, useRef, useState } from 'react'
import { useStore, type RibbonTab, type Tool } from '../store.js'
import { useAi } from '../aiStore.js'
import { containsPdf, filesToElements } from '../util/insert.js'
import { newTable } from './TableBlock.js'
import { ShapePreview } from './ShapeBlock.js'
import { indentSelection } from '../util/lists.js'
import {
  FONT_SIZES,
  applyFontSize,
  currentFontSize,
  exec,
  stepFontSize
} from '../util/richtext.js'
import { SearchBox } from './SearchBox.js'
import { TAGS, TAG_SHORTCUTS, type TagId } from '@shared/tags.js'
import { applyTag } from '../util/tags.js'
import type { PageBackground, ShapeKind } from '@shared/types.js'
import {
  AlignCenterIcon,
  AlignLeftIcon,
  AlignRightIcon,
  BulletListIcon,
  EraserIcon,
  ImageIcon,
  LassoIcon,
  MarkerIcon,
  MoonIcon,
  MicIcon,
  NumberListIcon,
  PenIcon,
  LinkIcon,
  RedoIcon,
  SunIcon,
  SparkIcon,
  TableIcon,
  UndoIcon
} from './icons.js'

function formatTime(ms: number): string {
  return new Date(ms).toLocaleTimeString('de-CH', { hour: '2-digit', minute: '2-digit' })
}

function formatElapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000))
  const m = Math.floor(total / 60)
  const s = total % 60
  return `${m}:${s.toString().padStart(2, '0')}`
}

/**
 * Eigene Komponente statt Teil der grossen Ribbon-Funktion: die Sekundenuhr soll nur dieses
 * kleine Abzeichen neu rendern, nicht das ganze (schwere) Menüband. Bleibt sichtbar, egal welches
 * Register offen ist — genau der Punkt, wenn man während der Aufnahme woanders weiterschreibt.
 */
function RecordingBadge(): React.ReactElement | null {
  const recording = useStore((s) => s.recording)
  const stopRecording = useStore((s) => s.stopRecording)
  const [now, setNow] = useState(() => Date.now())

  useEffect(() => {
    if (!recording) return
    const id = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(id)
  }, [recording])

  if (!recording) return null

  return (
    <button
      className="recording-badge"
      onClick={() => void stopRecording()}
      title={`Aufnahme läuft auf „${recording.pageTitle}“. Zum Stoppen klicken`}
    >
      <span className="recording-dot" />
      Aufnahme {formatElapsed(now - recording.startedAt)}
    </button>
  )
}

const TABS: { id: RibbonTab; label: string }[] = [
  { id: 'start', label: 'Start' },
  { id: 'draw', label: 'Zeichnen' },
  { id: 'insert', label: 'Einfügen' },
  { id: 'view', label: 'Ansicht' }
]

const DRAW_TOOLS: { id: Tool; label: string; icon: React.ReactElement; hint: string }[] = [
  { id: 'pen', label: 'Stift', icon: <PenIcon size={18} />, hint: 'Freihand zeichnen' },
  { id: 'highlighter', label: 'Marker', icon: <MarkerIcon size={18} />, hint: 'Transparent markieren' },
  { id: 'eraser', label: 'Radierer', icon: <EraserIcon size={18} />, hint: 'Ganze Striche löschen' },
  { id: 'lasso', label: 'Lasso', icon: <LassoIcon size={18} />, hint: 'Handschrift und Objekte einkreisen' }
]

const PEN_COLORS = ['#1b1d22', '#1d4ed8', '#dc2626', '#15803d', '#7c3aed', '#b45309']
const HIGHLIGHT_COLORS = ['#ffe066', '#a7f3d0', '#bfdbfe', '#fbcfe8', '#fed7aa']
const TEXT_COLORS = ['#171a1f', '#dc2626', '#1d4ed8', '#15803d', '#7c3aed', '#b45309', '#0891b2', '#64748b']

const BACKGROUNDS: { id: PageBackground; label: string }[] = [
  { id: 'blank', label: 'Leer' },
  { id: 'lines', label: 'Liniert' },
  { id: 'grid', label: 'Raster' },
  { id: 'dots', label: 'Punkte' }
]

const STYLES: { label: string; tag: string }[] = [
  { label: 'Fliesstext', tag: 'P' },
  { label: 'Titel', tag: 'H1' },
  { label: 'Überschrift 1', tag: 'H2' },
  { label: 'Überschrift 2', tag: 'H3' }
]

const DRAW_TOOL_IDS: Tool[] = ['pen', 'highlighter', 'eraser', 'lasso']

const SHAPES: { id: ShapeKind; label: string }[] = [
  { id: 'rect', label: 'Rechteck' },
  { id: 'rounded', label: 'Abgerundet' },
  { id: 'ellipse', label: 'Ellipse' },
  { id: 'triangle', label: 'Dreieck' },
  { id: 'diamond', label: 'Raute' },
  { id: 'line', label: 'Linie' },
  { id: 'arrow', label: 'Pfeil' }
]

const FILL_COLORS = ['#ffe066', '#a7f3d0', '#bfdbfe', '#fbcfe8', '#fed7aa', '#e5e7eb', '#ffffff']
const LINE_WIDTHS = [1, 2, 3, 5, 8]

/**
 * Werkzeuggruppe mit Beschriftung unter den Schaltflächen — wie in Word/OneNote. `rows={2}`
 * stapelt den Inhalt spaltenweise auf zwei Reihen: das Menüband bleibt dadurch schmal genug,
 * dass es auch bei vielen Schaltflächen nicht seitlich wegrutscht.
 */
function Group({
  label,
  rows = 1,
  children
}: {
  label: string
  rows?: 1 | 2
  children: React.ReactNode
}): React.ReactElement {
  return (
    <div className="rb-group">
      <div className={`rb-items${rows === 2 ? ' rb-rows2' : ''}`}>{children}</div>
      <div className="rb-group-label">{label}</div>
    </div>
  )
}

/** Alles im Menüband darf den Fokus nicht aus dem Textblock ziehen, sonst ist die Auswahl weg. */
function keepFocus(e: React.PointerEvent | React.MouseEvent): void {
  e.preventDefault()
}

function ColorMenu({
  label,
  title,
  colors,
  underline,
  wide,
  noneLabel,
  onPick
}: {
  label: string
  title: string
  colors: string[]
  underline: string
  /** Beschriftetes Feld statt schmalem Buchstaben — für Gruppen mit wenig Kontext. */
  wide?: boolean
  /** Erste Wahl im Menü ist „ohne“ — spart der Formstil-Gruppe eine eigene Schaltfläche. */
  noneLabel?: string
  onPick: (color: string | null) => void
}): React.ReactElement {
  const [open, setOpen] = useState(false)
  const wrap = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const onDoc = (e: MouseEvent): void => {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false)
    }
    window.addEventListener('mousedown', onDoc)
    return () => window.removeEventListener('mousedown', onDoc)
  }, [open])

  return (
    <div className="rb-menu-wrap" ref={wrap}>
      <button
        className={`rb-btn rb-btn-color${wide ? ' rb-btn-color-wide' : ''}${open ? ' is-open' : ''}`}
        title={title}
        onPointerDown={keepFocus}
        onClick={() => setOpen((v) => !v)}
      >
        <span className="rb-color-glyph">{label}</span>
        <span className="rb-color-bar" style={{ background: underline }} />
        <span className="rb-caret">▾</span>
      </button>
      {open && (
        <div className="rb-menu" onPointerDown={keepFocus}>
          {noneLabel && (
            <button
              className="rb-menu-none"
              onClick={() => {
                onPick(null)
                setOpen(false)
              }}
            >
              {noneLabel}
            </button>
          )}
          {colors.map((c) => (
            <button
              key={c}
              className="swatch square"
              style={{ background: c }}
              title={c}
              onClick={() => {
                onPick(c)
                setOpen(false)
              }}
            />
          ))}
        </div>
      )}
    </div>
  )
}

function TagChip({ id }: { id: TagId }): React.ReactElement {
  const t = TAGS.find((d) => d.id === id)!
  return (
    <span className={`tag-chip tag-chip-${t.id}`} style={{ '--tag-color': t.color } as React.CSSProperties}>
      {t.glyph}
    </span>
  )
}

/**
 * Tags in einer schmalen Gruppe: die Aufgabe (das häufigste Tag) direkt, alle anderen und die
 * Übersicht im Menü dahinter. Als eigene Schaltflächen nebeneinander war die Gruppe so breit,
 * dass das Menüband in eine zweite Zeile umbrach.
 */
function TagMenu({
  onPick,
  onOverview
}: {
  onPick: (id: TagId) => void
  onOverview: () => void
}): React.ReactElement {
  const [open, setOpen] = useState(false)
  const wrap = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const onDoc = (e: MouseEvent): void => {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false)
    }
    window.addEventListener('mousedown', onDoc)
    return () => window.removeEventListener('mousedown', onDoc)
  }, [open])

  return (
    <div className="rb-menu-wrap rb-split" ref={wrap}>
      <button
        className="rb-btn rb-btn-wide"
        onPointerDown={keepFocus}
        onClick={() => onPick('todo')}
        title={`Aufgabe (Strg+${TAG_SHORTCUTS.todo})`}
      >
        <TagChip id="todo" />
        <span>Aufgabe</span>
      </button>
      <button
        className={`rb-btn rb-split-caret${open ? ' is-open' : ''}`}
        onPointerDown={keepFocus}
        onClick={() => setOpen((v) => !v)}
        title="Weitere Tags"
      >
        ▾
      </button>
      {open && (
        <div className="rb-menu rb-menu-list" onPointerDown={keepFocus}>
          {TAGS.map((t) => (
            <button
              key={t.id}
              className="rb-menu-item"
              onClick={() => {
                onPick(t.id)
                setOpen(false)
              }}
            >
              <TagChip id={t.id} />
              <span className="rb-menu-item-label">{t.label}</span>
              {TAG_SHORTCUTS[t.id] && <span className="rb-menu-item-key">Strg+{TAG_SHORTCUTS[t.id]}</span>}
            </button>
          ))}
          <div className="rb-menu-sep" />
          <button
            className="rb-menu-item"
            onClick={() => {
              setOpen(false)
              onOverview()
            }}
          >
            <span className="rb-menu-item-label">Übersicht aller Aufgaben …</span>
          </button>
        </div>
      )}
    </div>
  )
}

export function Ribbon(): React.ReactElement {
  const tool = useStore((s) => s.tool)
  const setTool = useStore((s) => s.setTool)
  const tab = useStore((s) => s.ribbonTab)
  const setTab = useStore((s) => s.setRibbonTab)
  const setBackstage = useStore((s) => s.setBackstage)
  const penColor = useStore((s) => s.penColor)
  const penSize = useStore((s) => s.penSize)
  const highlighterColor = useStore((s) => s.highlighterColor)
  const setPen = useStore((s) => s.setPen)
  const setHighlighterColor = useStore((s) => s.setHighlighterColor)
  const recording = useStore((s) => s.recording)
  const startRecording = useStore((s) => s.startRecording)
  const stopRecording = useStore((s) => s.stopRecording)
  const aiOpen = useAi((s) => s.open)
  const setAiOpen = useAi((s) => s.setOpen)
  const page = useStore((s) => s.page)
  const setBackground = useStore((s) => s.setBackground)
  const viewport = useStore((s) => s.viewport)
  const setViewport = useStore((s) => s.setViewport)
  const collapsed = useStore((s) => s.ribbonCollapsed)
  const setCollapsed = useStore((s) => s.setRibbonCollapsed)
  const theme = useStore((s) => s.theme)
  const toggleTheme = useStore((s) => s.toggleTheme)
  const setLinkPicker = useStore((s) => s.setLinkPicker)
  const setTagsOpen = useStore((s) => s.setTagsOpen)
  const setNotice = useStore((s) => s.setNotice)
  const dirty = useStore((s) => s.dirty)
  const mtimeMs = useStore((s) => s.mtimeMs)
  const undo = useStore((s) => s.undo)
  const redo = useStore((s) => s.redo)
  const addElements = useStore((s) => s.addElements)
  const shapeKind = useStore((s) => s.shapeKind)
  const shapeStroke = useStore((s) => s.shapeStroke)
  const shapeFill = useStore((s) => s.shapeFill)
  const shapeWidth = useStore((s) => s.shapeWidth)
  const setShapeStyle = useStore((s) => s.setShapeStyle)
  const selection = useStore((s) => s.selection)
  const commit = useStore((s) => s.commit)
  const sectionPath = useStore((s) => s.sectionPath())
  const topZ = useStore((s) => s.topZ)
  const promptImport = useStore((s) => s.promptImport)

  const fileInput = useRef<HTMLInputElement>(null)
  const [inserting, setInserting] = useState(false)
  const [fontSize, setFontSize] = useState<number | null>(null)

  // Das Schriftgrad-Feld zeigt, was an der Schreibmarke gilt — wie in Word. Ohne das Mitlaufen
  // stünde dort immer nur eine Aufforderung und man wüsste nie, wie groß der Text gerade ist.
  useEffect(() => {
    const update = (): void => setFontSize(currentFontSize())
    update()
    document.addEventListener('selectionchange', update)
    return () => document.removeEventListener('selectionchange', update)
  }, [])

  const setSize = (px: number): void => {
    applyFontSize(px)
    setFontSize(currentFontSize())
  }

  const stepSize = (direction: 1 | -1): void => {
    stepFontSize(direction)
    setFontSize(currentFontSize())
  }

  // Eine ungewöhnliche Größe (aus einer eingefügten Seite) darf nicht aus dem Feld fallen.
  const sizeOptions =
    fontSize && !FONT_SIZES.includes(fontSize) ? [...FONT_SIZES, fontSize].sort((a, b) => a - b) : FONT_SIZES

  const inking = tool === 'pen' || tool === 'highlighter'

  const onFiles = async (e: React.ChangeEvent<HTMLInputElement>): Promise<void> => {
    const files = [...(e.target.files ?? [])]
    e.target.value = ''
    if (!files.length || !sectionPath) return
    // Oben links im sichtbaren Ausschnitt einfügen, nicht am Seitenursprung.
    const x = (-viewport.tx + 60) / viewport.zoom
    const y = (-viewport.ty + 60) / viewport.zoom
    if (containsPdf(files)) {
      promptImport(files, sectionPath, { x, y }, topZ())
      return
    }
    setInserting(true)
    try {
      addElements(await filesToElements(files, sectionPath, { x, y }, topZ()))
    } finally {
      setInserting(false)
    }
  }

  const pickTool = (id: Tool): void => {
    setTool(id)
    if (DRAW_TOOL_IDS.includes(id)) setTab('draw')
  }

  /** Ein Klick, ein Stift: schaltet zwischen Zeigen und Zeichnen hin und her. */
  const togglePen = (): void => {
    setTool(inking ? 'select' : 'pen')
  }

  /** Form-Werkzeug scharf machen: der nächste Zug auf der Seite zieht diese Form auf. */
  const pickShape = (id: ShapeKind): void => {
    setShapeStyle({ kind: id })
    setTool(tool === 'shape' && shapeKind === id ? 'select' : 'shape')
  }

  const selectedShapes = (page?.elements ?? []).filter(
    (el) => el.kind === 'shape' && selection.includes(el.id)
  )

  /**
   * Stil gilt für die nächste Form — und, wenn gerade welche ausgewählt sind, sofort auch für
   * diese. So muss man nicht erst löschen und neu zeichnen, um eine Farbe zu korrigieren.
   */
  const styleShapes = (patch: { stroke?: string; fill?: string | null; width?: number }): void => {
    setShapeStyle(patch)
    if (!selectedShapes.length) return
    commit(
      selectedShapes.map((el) => ({
        t: 'updEl' as const,
        id: el.id,
        before: {},
        after: {
          ...(patch.stroke !== undefined ? { stroke: patch.stroke } : {}),
          ...('fill' in patch ? { fill: patch.fill ?? null } : {}),
          ...(patch.width !== undefined ? { strokeWidth: patch.width } : {})
        }
      }))
    )
  }

  const insertTable = (): void => {
    const x = (-viewport.tx + 60) / viewport.zoom
    const y = (-viewport.ty + 60) / viewport.zoom
    addElements([newTable(x, y, topZ())])
  }

  const noPage = !page

  // Klick auf das offene Register klappt das Menüband zu und wieder auf — wie in Office.
  const clickTab = (id: RibbonTab): void => {
    if (tab === id) setCollapsed(!collapsed)
    else {
      setTab(id)
      setCollapsed(false)
    }
  }

  const status = !page ? null : dirty ? 'speichert …' : mtimeMs ? `gespeichert · ${formatTime(mtimeMs)}` : 'gespeichert'

  return (
    <div className={`ribbon${collapsed ? ' is-collapsed' : ''}`}>
      <div className="ribbon-tabs">
        <button className="ribbon-file-tab" onClick={() => setBackstage(true)}>
          Datei
        </button>
        {TABS.map((t) => (
          <button
            key={t.id}
            className={`ribbon-tab${tab === t.id && !collapsed ? ' is-active' : ''}`}
            onClick={() => clickTab(t.id)}
          >
            {t.label}
          </button>
        ))}

        <SearchBox />

        <RecordingBadge />

        <div className="ribbon-quick">
          <button className="rb-icon" onClick={undo} title="Rückgängig (Strg+Z)" disabled={noPage}>
            <UndoIcon />
          </button>
          <button className="rb-icon" onClick={redo} title="Wiederholen (Strg+Shift+Z)" disabled={noPage}>
            <RedoIcon />
          </button>
          <span
            className={`ribbon-status${status ? '' : ' is-empty'}`}
            title={status ?? ''}
            aria-live="polite"
          >
            <span className={`save-dot${dirty ? ' is-dirty' : ''}`} />
            <span className="ribbon-status-text">{status}</span>
          </span>
          <button
            className="rb-icon"
            onClick={toggleTheme}
            title={theme === 'dark' ? 'Zum hellen Modus wechseln' : 'Zum dunklen Modus wechseln'}
            aria-label={theme === 'dark' ? 'Hellen Modus einschalten' : 'Dunklen Modus einschalten'}
          >
            {theme === 'dark' ? <SunIcon /> : <MoonIcon />}
          </button>
          <button
            className="rb-icon"
            onClick={() => setCollapsed(!collapsed)}
            title={collapsed ? 'Menüband anzeigen (Strg+F1)' : 'Menüband einklappen (Strg+F1)'}
          >
            {collapsed ? '⌄' : '⌃'}
          </button>
        </div>
      </div>

      <div className={`ribbon-bar${noPage ? ' is-disabled' : ''}`} hidden={collapsed}>
        {tab === 'start' && (
          <>
            <Group label="Schriftart">
              <select
                className="rb-select rb-select-style"
                value=""
                onChange={(e) => {
                  exec('formatBlock', e.target.value)
                  e.target.value = ''
                }}
                title="Formatvorlage"
              >
                <option value="" disabled>
                  Formatvorlage
                </option>
                {STYLES.map((s) => (
                  <option key={s.tag} value={s.tag}>
                    {s.label}
                  </option>
                ))}
              </select>
              <select
                className="rb-select rb-select-size"
                value={fontSize ?? ''}
                onChange={(e) => setSize(Number(e.target.value))}
                title="Schriftgrad"
              >
                {fontSize === null && (
                  <option value="" disabled>
                    Grösse
                  </option>
                )}
                {sizeOptions.map((px) => (
                  <option key={px} value={px}>
                    {px}
                  </option>
                ))}
              </select>
              <button
                className="rb-btn rb-a-up"
                onPointerDown={keepFocus}
                onClick={() => stepSize(1)}
                title="Schrift vergrössern (Strg+Shift+>)"
              >
                A
              </button>
              <button
                className="rb-btn rb-a-down"
                onPointerDown={keepFocus}
                onClick={() => stepSize(-1)}
                title="Schrift verkleinern (Strg+Shift+<)"
              >
                A
              </button>
              <span className="rb-sep" />
              <button
                className="rb-btn rb-b"
                onPointerDown={keepFocus}
                onClick={() => exec('bold')}
                title="Fett (Strg+B)"
              >
                F
              </button>
              <button
                className="rb-btn rb-i"
                onPointerDown={keepFocus}
                onClick={() => exec('italic')}
                title="Kursiv (Strg+I)"
              >
                K
              </button>
              <button
                className="rb-btn rb-u"
                onPointerDown={keepFocus}
                onClick={() => exec('underline')}
                title="Unterstrichen (Strg+U)"
              >
                U
              </button>
              <button
                className="rb-btn rb-s"
                onPointerDown={keepFocus}
                onClick={() => exec('strikeThrough')}
                title="Durchgestrichen"
              >
                S
              </button>
              <ColorMenu
                label="A"
                title="Schriftfarbe"
                colors={TEXT_COLORS}
                underline="#dc2626"
                onPick={(c) => c && exec('foreColor', c)}
              />
              <ColorMenu
                label="A"
                title="Texthervorhebung"
                colors={HIGHLIGHT_COLORS}
                underline="#ffe066"
                onPick={(c) => c && exec('hiliteColor', c)}
              />
              <button
                className="rb-btn"
                onPointerDown={keepFocus}
                onClick={() => exec('removeFormat')}
                title="Formatierung löschen"
              >
                Tx
              </button>
            </Group>

            <Group label="Absatz">
              <button
                className="rb-btn"
                onPointerDown={keepFocus}
                onClick={() => exec('insertUnorderedList')}
                title="Aufzählung"
              >
                <BulletListIcon />
              </button>
              <button
                className="rb-btn"
                onPointerDown={keepFocus}
                onClick={() => exec('insertOrderedList')}
                title="Nummerierung"
              >
                <NumberListIcon />
              </button>
              <button
                className="rb-btn"
                onPointerDown={keepFocus}
                onClick={() => indentSelection(-1)}
                title="Einzug verkleinern"
              >
                ⇤
              </button>
              <button
                className="rb-btn"
                onPointerDown={keepFocus}
                onClick={() => indentSelection(1)}
                title="Einzug vergrössern"
              >
                ⇥
              </button>
              <span className="rb-sep" />
              <button
                className="rb-btn"
                onPointerDown={keepFocus}
                onClick={() => exec('justifyLeft')}
                title="Linksbündig"
              >
                <AlignLeftIcon />
              </button>
              <button
                className="rb-btn"
                onPointerDown={keepFocus}
                onClick={() => exec('justifyCenter')}
                title="Zentriert"
              >
                <AlignCenterIcon />
              </button>
              <button
                className="rb-btn"
                onPointerDown={keepFocus}
                onClick={() => exec('justifyRight')}
                title="Rechtsbündig"
              >
                <AlignRightIcon />
              </button>
            </Group>

            <Group label="Tags">
              <TagMenu
                onPick={(id) => {
                  if (!applyTag(id)) setNotice('Klick zuerst in einen Textblock, um ein Tag zu setzen.')
                }}
                onOverview={() => setTagsOpen(true)}
              />
            </Group>

            <Group label="Stift">
              <button
                className={`rb-btn rb-btn-wide${inking ? ' is-active' : ''}`}
                onClick={togglePen}
                title="Stift ein-/ausschalten"
              >
                <PenIcon size={18} />
                <span>{inking ? 'Stift aus' : 'Stift an'}</span>
              </button>
              <span className="rb-swatches">
                {PEN_COLORS.map((c) => (
                  <button
                    key={c}
                    className={`swatch square${penColor === c ? ' is-active' : ''}`}
                    style={{ background: c }}
                    onClick={() => {
                      setPen({ color: c })
                      if (!inking) setTool('pen')
                    }}
                    title={`Stiftfarbe ${c}`}
                  />
                ))}
              </span>
            </Group>

            <Group label="Assistent">
              <button
                className={`rb-btn rb-btn-wide${aiOpen ? ' is-active' : ''}`}
                onClick={() => setAiOpen(!aiOpen)}
                title="Stell Fragen zu deinen Notizen. Der Assistent sucht, liest Seiten und schaut sich Handschrift und Skizzen an."
              >
                <SparkIcon size={18} />
                <span>{aiOpen ? 'Assistent zu' : 'Assistent'}</span>
              </button>
            </Group>
          </>
        )}

        {tab === 'draw' && (
          <>
            <Group label="Werkzeuge">
              {DRAW_TOOLS.map((t) => (
                <button
                  key={t.id}
                  title={t.hint}
                  className={`rb-btn rb-btn-wide${tool === t.id ? ' is-active' : ''}`}
                  onClick={() => pickTool(t.id)}
                >
                  {t.icon}
                  <span>{t.label}</span>
                </button>
              ))}
              <button
                className={`rb-btn rb-btn-wide${tool === 'select' ? ' is-active' : ''}`}
                onClick={() => setTool('select')}
                title="Zurück zum Auswählen und Schreiben"
              >
                <span>Zeiger</span>
              </button>
            </Group>

            <Group label="Farbe und Stärke">
              <span className="rb-swatches">
                {(tool === 'highlighter' ? HIGHLIGHT_COLORS : PEN_COLORS).map((c) => (
                  <button
                    key={c}
                    className={`swatch square${(tool === 'highlighter' ? highlighterColor : penColor) === c ? ' is-active' : ''}`}
                    style={{ background: c }}
                    onClick={() => (tool === 'highlighter' ? setHighlighterColor(c) : setPen({ color: c }))}
                    title={c}
                  />
                ))}
              </span>
              <input
                className="slider"
                type="range"
                min={1}
                max={12}
                step={0.2}
                value={penSize}
                onChange={(e) => setPen({ size: Number(e.target.value) })}
                disabled={!inking}
                title="Strichstärke"
              />
              <span className="rb-value">{penSize.toFixed(1)}</span>
            </Group>
          </>
        )}

        {tab === 'insert' && (
          <>
            <Group label="Objekte" rows={2}>
              <button
                className="rb-btn rb-btn-wide"
                onClick={() => fileInput.current?.click()}
                disabled={inserting || noPage}
                title="PDFs und Bilder kommen direkt auf die Seite, alles andere wird als Anhang eingefügt (geht auch per Drag & Drop)"
              >
                <ImageIcon size={18} />
                <span>{inserting ? 'Wird eingefügt …' : 'Datei einfügen'}</span>
              </button>
              {/* Bewusst ohne accept-Filter: was sich nicht drucken lässt, wird zur Anlage. */}
              <input ref={fileInput} type="file" multiple hidden onChange={(e) => void onFiles(e)} />
              <button className="rb-btn rb-btn-wide" onClick={insertTable} disabled={noPage} title="Tabelle einfügen">
                <TableIcon size={18} />
                <span>Tabelle</span>
              </button>
              <button
                className="rb-btn rb-btn-wide"
                onPointerDown={keepFocus}
                onClick={() => setLinkPicker({ fromAt: false })}
                disabled={noPage}
                title="Verknüpfung zu einer anderen Seite (Strg+K). Im Text reicht auch ein @"
              >
                <LinkIcon size={18} />
                <span>Verknüpfung</span>
              </button>
              <button
                className={`rb-btn rb-btn-wide${recording ? ' is-active' : ''}`}
                onClick={() => void (recording ? stopRecording() : startRecording())}
                disabled={!recording && noPage}
                title={
                  recording
                    ? `Aufnahme läuft auf „${recording.pageTitle}“. Hier stoppen`
                    : 'Nimmt Ton auf und hängt ihn beim Stoppen an diese Seite. Die Aufnahme läuft weiter, auch wenn du zwischendurch die Seite wechselst.'
                }
              >
                <MicIcon size={18} />
                <span>{recording ? 'Aufnahme stoppen' : 'Audio aufnehmen'}</span>
              </button>
            </Group>

            {/* Jede Schaltfläche zeigt die Form so, wie sie mit dem aktuellen Stil entsteht —
                man muss sie nicht erst aufziehen, um Farbe und Strichstärke zu sehen. */}
            <Group label="Formen" rows={2}>
              {SHAPES.map((sh) => (
                <button
                  key={sh.id}
                  className={`rb-btn rb-btn-shape${tool === 'shape' && shapeKind === sh.id ? ' is-active' : ''}`}
                  onClick={() => pickShape(sh.id)}
                  disabled={noPage}
                  title={`${sh.label} aufziehen. Danach ist automatisch wieder der Zeiger aktiv`}
                >
                  <ShapePreview
                    shape={sh.id}
                    w={26}
                    h={20}
                    stroke={shapeStroke}
                    fill={shapeFill}
                    strokeWidth={Math.min(shapeWidth, 3)}
                  />
                </button>
              ))}
            </Group>

            <Group label="Formstil" rows={2}>
              <ColorMenu
                label="Kontur"
                title="Konturfarbe"
                colors={TEXT_COLORS}
                underline={shapeStroke}
                wide
                onPick={(c) => c && styleShapes({ stroke: c })}
              />
              <ColorMenu
                label="Füllung"
                title="Füllfarbe. Ohne Füllung wird die Form zum Rahmen"
                colors={FILL_COLORS}
                underline={shapeFill ?? 'transparent'}
                wide
                noneLabel="ohne Füllung"
                onPick={(c) => styleShapes({ fill: c })}
              />
              <select
                className="rb-select rb-select-width"
                value={shapeWidth}
                onChange={(e) => styleShapes({ width: Number(e.target.value) })}
                title="Linienstärke"
              >
                {LINE_WIDTHS.map((w) => (
                  <option key={w} value={w}>
                    {w} px
                  </option>
                ))}
              </select>
            </Group>
          </>
        )}

        {tab === 'view' && (
          <>
            <Group label="Seitenhintergrund">
              {BACKGROUNDS.map((b) => (
                <button
                  key={b.id}
                  className={`rb-btn rb-btn-wide${(page?.background ?? 'lines') === b.id ? ' is-active' : ''}`}
                  onClick={() => setBackground(b.id)}
                  disabled={noPage}
                >
                  <span className={`rb-bg-preview rb-bg-${b.id}`} />
                  <span>{b.label}</span>
                </button>
              ))}
            </Group>

            <Group label="Zoom">
              <button
                className="rb-btn"
                onClick={() => setViewport({ ...viewport, zoom: Math.max(0.15, viewport.zoom - 0.15) })}
                title="Verkleinern"
              >
                −
              </button>
              <span className="rb-value rb-zoom">{Math.round(viewport.zoom * 100)}%</span>
              <button
                className="rb-btn"
                onClick={() => setViewport({ ...viewport, zoom: Math.min(6, viewport.zoom + 0.15) })}
                title="Vergrössern"
              >
                +
              </button>
              <button className="rb-btn rb-btn-wide" onClick={() => setViewport({ tx: 0, ty: 0, zoom: 1 })}>
                <span>100 % · Anfang</span>
              </button>
            </Group>

            <Group label="Darstellung">
              <button
                className="rb-btn rb-btn-wide"
                onClick={toggleTheme}
                title={theme === 'dark' ? 'Helle Oberfläche und Notizinhalte' : 'Dunkle Oberfläche und invertierte Notizinhalte'}
              >
                {theme === 'dark' ? <SunIcon size={18} /> : <MoonIcon size={18} />}
                <span>{theme === 'dark' ? 'Hell' : 'Dunkel'}</span>
              </button>
            </Group>
          </>
        )}
      </div>
    </div>
  )
}
