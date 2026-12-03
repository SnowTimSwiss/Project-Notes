import { useEffect, useState } from 'react'
import { useStore } from './store.js'
import { NotebookRail } from './components/NotebookRail.js'
import { PageList } from './components/PageList.js'
import { ResizablePane } from './components/ResizablePane.js'
import { Ribbon } from './components/Ribbon.js'
import { Backstage } from './components/Backstage.js'
import { LinkPicker } from './components/LinkPicker.js'
import { UpdateBanner } from './components/UpdateBanner.js'
import { TagsPanel } from './components/TagsPanel.js'
import { TAGS, TAG_SHORTCUTS } from '@shared/tags.js'
import { applyTag } from './util/tags.js'
import { ImportDialog } from './components/ImportDialog.js'
import { PageCanvas } from './components/PageCanvas.js'
import { AiPanel } from './components/AiPanel.js'
import { useAi } from './aiStore.js'
import { containsPdf, filesToElements } from './util/insert.js'
import { stepFontSize, watchSelection } from './util/richtext.js'
import { handleAiInvoke } from './util/aiBridge.js'

function usePersisted(key: string, fallback: number): [number, (v: number) => void] {
  const [value, setValue] = useState(() => {
    const raw = Number(localStorage.getItem(key))
    return raw > 0 ? raw : fallback
  })
  useEffect(() => {
    localStorage.setItem(key, String(value))
  }, [key, value])
  return [value, setValue]
}

function usePersistedFlag(key: string): [boolean, (v: boolean) => void] {
  const [value, setValue] = useState(() => localStorage.getItem(key) === '1')
  useEffect(() => {
    localStorage.setItem(key, value ? '1' : '0')
  }, [key, value])
  return [value, setValue]
}

export default function App(): React.ReactElement {
  const init = useStore((s) => s.init)
  const page = useStore((s) => s.page)
  const spaces = useStore((s) => s.spaces)
  const notice = useStore((s) => s.notice)
  const noticeKey = useStore((s) => s.noticeKey)
  const muteNotice = useStore((s) => s.muteNotice)
  const setNotice = useStore((s) => s.setNotice)
  const backstage = useStore((s) => s.backstage)
  const aiOpen = useAi((s) => s.open)
  const setAiOpen = useAi((s) => s.setOpen)
  const listenAi = useAi((s) => s.listen)
  const loadAiProfiles = useAi((s) => s.loadProfiles)

  const [nbWidth, setNbWidth] = usePersisted('ui-nb-width', 216)
  const [nbCollapsed, setNbCollapsed] = usePersistedFlag('ui-nb-collapsed')
  const [pagesWidth, setPagesWidth] = usePersisted('ui-pages-width', 240)
  const [pagesCollapsed, setPagesCollapsed] = usePersistedFlag('ui-pages-collapsed')
  const [aiWidth, setAiWidth] = usePersisted('ui-ai-width', 340)

  useEffect(() => {
    void init()
  }, [init])

  // Ereignisstrom des Assistenten und die Gegenrichtung (Hauptprozess fragt den Renderer).
  useEffect(() => listenAi(), [listenAi])
  useEffect(() => void loadAiProfiles(), [loadAiProfiles])
  useEffect(() => window.notes.onAiInvoke(handleAiInvoke), [])

  // Das Menüband formatiert die zuletzt im Text gesetzte Auswahl — die muss laufend mitlaufen.
  useEffect(() => watchSelection(), [])

  useEffect(() => window.notes.onNotice((text) => useStore.getState().setNotice(text)), [])

  useEffect(() => {
    return window.notes.onVaultChange((change) => {
      const state = useStore.getState()
      if (change.kind === 'tree') {
        void state.refreshTree()
        return
      }
      if (change.file !== state.currentFile) return
      if (state.dirty) {
        state.setNotice(
          'Diese Seite wurde auf einem anderen Gerät geändert. Beim nächsten Speichern wird die andere Fassung als Konfliktkopie aufbewahrt.'
        )
      } else {
        void state.reloadPage()
      }
    })
  }, [])

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      const state = useStore.getState()
      // Auch Such- und Umbenennen-Felder zählen als "im Text" — sonst löscht ein Delete beim
      // Tippen im Suchfeld die Auswahl auf der Seite.
      const target = e.target as HTMLElement | null
      const inText =
        target?.isContentEditable === true ||
        target instanceof HTMLInputElement ||
        target instanceof HTMLTextAreaElement

      if (e.ctrlKey && e.key.toLowerCase() === 'z') {
        e.preventDefault()
        if (e.shiftKey) state.redo()
        else state.undo()
        return
      }
      if (e.ctrlKey && e.key.toLowerCase() === 'y') {
        e.preventDefault()
        state.redo()
        return
      }
      if (e.ctrlKey && e.key.toLowerCase() === 's') {
        e.preventDefault()
        void state.save()
        return
      }
      if (e.ctrlKey && e.key.toLowerCase() === 'p') {
        e.preventDefault()
        const inking = state.tool === 'pen' || state.tool === 'highlighter'
        state.setTool(inking ? 'select' : 'pen')
        return
      }
      // Escape ist der Notausgang: erst raus aus dem Text, dann zurück zum Zeiger, zuletzt die
      // Auswahl aufheben. So kommt man aus jedem Werkzeug mit derselben Taste zurück.
      if (e.key === 'Escape') {
        if (state.backstage) {
          state.setBackstage(false)
          return
        }
        if (inText) {
          target?.blur()
          return
        }
        if (state.tool !== 'select') {
          state.setTool('select')
          return
        }
        if (state.selection.length || state.selectedStrokes.length) {
          state.setSelection([])
          state.setSelectedStrokes([])
        }
        return
      }
      // Strg+F springt ins Suchfeld im Menüband — dorthin, wo in Office auch gesucht wird.
      if (e.ctrlKey && e.key.toLowerCase() === 'f') {
        e.preventDefault()
        const input = document.getElementById('notes-search-input')
        if (input instanceof HTMLInputElement) {
          input.focus()
          input.select()
        }
        return
      }
      // Strg+1…5 setzen Tags wie in OneNote; ohne Textblock-Ziel bleibt die Taste unberührt.
      if (e.ctrlKey && !e.altKey && !e.shiftKey) {
        const tag = TAGS.find((t) => TAG_SHORTCUTS[t.id] === e.key)
        if (tag && applyTag(tag.id)) {
          e.preventDefault()
          return
        }
      }
      if (e.ctrlKey && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        state.setLinkPicker({ fromAt: false })
        return
      }
      if (e.ctrlKey && e.key.toLowerCase() === 'd') {
        e.preventDefault()
        state.duplicateSelected()
        return
      }
      // Ausserhalb von Textfeldern wählt Strg+A die ganze Seite aus — innerhalb eines Textblocks
      // bleibt es wie gewohnt beim Text.
      if (e.ctrlKey && e.key.toLowerCase() === 'a' && !inText && !state.backstage) {
        e.preventDefault()
        state.selectAll()
        return
      }
      // Word-Kürzel für die Schriftgröße; auf der Schweizer Tastatur liegen < und > auf
      // derselben Taste, deshalb zählt hier das Zeichen und nicht der Tastencode.
      if (e.ctrlKey && (e.key === '>' || e.key === '<')) {
        e.preventDefault()
        stepFontSize(e.key === '>' ? 1 : -1)
        return
      }
      if (e.ctrlKey && e.key === 'F1') {
        e.preventDefault()
        state.setRibbonCollapsed(!state.ribbonCollapsed)
        return
      }
      if (e.ctrlKey && e.key === '0') {
        e.preventDefault()
        state.setViewport({ tx: 0, ty: 0, zoom: 1 })
        return
      }
      // Werkzeugwechsel mit einem Buchstaben — nur, wenn gerade nicht getippt wird.
      if (!inText && !e.ctrlKey && !e.altKey && !e.metaKey) {
        // Das passende Register mitzuziehen ist die einzige Rückmeldung, dass die Taste
        // überhaupt etwas getan hat — ausser beim Zeiger, der nirgends hingehört.
        const tools: Record<string, [Parameters<typeof state.setTool>[0], 'draw' | 'insert' | null]> = {
          v: ['select', null],
          p: ['pen', 'draw'],
          m: ['highlighter', 'draw'],
          e: ['eraser', 'draw'],
          l: ['lasso', 'draw'],
          f: ['shape', 'insert']
        }
        const pick = tools[e.key.toLowerCase()]
        if (pick) {
          e.preventDefault()
          state.setTool(pick[0])
          if (pick[1]) state.setRibbonTab(pick[1])
          return
        }
      }

      if (
        (e.key === 'Delete' || e.key === 'Backspace') &&
        !inText &&
        (state.selection.length || state.selectedStrokes.length)
      ) {
        e.preventDefault()
        state.removeSelected()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  // Screenshots und Bilder aus der Zwischenablage landen direkt auf der Seite.
  useEffect(() => {
    const onPaste = async (e: ClipboardEvent): Promise<void> => {
      const files = [...(e.clipboardData?.files ?? [])]
      const state = useStore.getState()
      const section = state.sectionPath()
      if (!files.length || !section || !state.page) return
      e.preventDefault()
      const { tx, ty, zoom } = state.viewport
      const at = { x: (-tx + 80) / zoom, y: (-ty + 80) / zoom }
      if (containsPdf(files)) {
        state.promptImport(files, section, at, state.topZ())
      } else {
        state.addElements(await filesToElements(files, section, at, state.topZ()))
      }
    }
    const listener = (e: ClipboardEvent): void => void onPaste(e)
    window.addEventListener('paste', listener)
    return () => window.removeEventListener('paste', listener)
  }, [])

  useEffect(() => {
    const save = (): void => void useStore.getState().save()
    window.addEventListener('blur', save)
    window.addEventListener('beforeunload', save)
    return () => {
      window.removeEventListener('blur', save)
      window.removeEventListener('beforeunload', save)
    }
  }, [])

  return (
    <div className="app-shell">
      <Ribbon />
      <div className="app-body">
        <ResizablePane
          width={nbWidth}
          minWidth={170}
          maxWidth={420}
          collapsed={nbCollapsed}
          onWidthChange={setNbWidth}
          collapsedLabel="Notizbücher"
          onExpand={() => setNbCollapsed(false)}
        >
          <NotebookRail onCollapse={() => setNbCollapsed(true)} />
        </ResizablePane>

        <ResizablePane
          width={pagesWidth}
          minWidth={190}
          maxWidth={420}
          collapsed={pagesCollapsed}
          onWidthChange={setPagesWidth}
          collapsedLabel="Seiten"
          onExpand={() => setPagesCollapsed(false)}
        >
          <PageList onCollapse={() => setPagesCollapsed(true)} />
        </ResizablePane>

        <main className="main">
          {page ? (
            <>
              {notice && (
                <div className="notice">
                  <span>{notice}</span>
                  {noticeKey && (
                    <button className="ghost small" onClick={() => muteNotice(noticeKey)}>
                      nicht mehr anzeigen
                    </button>
                  )}
                  <button className="ghost small" onClick={() => setNotice(null)}>
                    ok
                  </button>
                </div>
              )}
              <PageCanvas />
            </>
          ) : (
            <div className="welcome">
              <h1>Project Notes</h1>
              <p>
                {spaces.length
                  ? 'Leg links ein Notizbuch und einen Abschnitt an und öffne dann eine Seite.'
                  : 'Wähl zuerst einen Speicherort. Am besten nimmst du einen Ordner in deiner Nextcloud, dann wird alles automatisch synchronisiert.'}
              </p>
              <ul className="welcome-hints">
                <li>Klick irgendwo auf die Seite und fang an zu tippen.</li>
                <li>Mit dem Stift kannst du immer direkt zeichnen, egal welches Werkzeug gerade aktiv ist.</li>
                <li>Mit einem Finger verschiebst du die Seite, mit zwei Fingern zoomst du.</li>
              </ul>
            </div>
          )}
        </main>

        {/* Der Assistent ist dieselbe einklappbare Spalte wie links, nur rechts angeschlagen. */}
        <ResizablePane
          width={aiWidth}
          minWidth={260}
          maxWidth={620}
          collapsed={!aiOpen}
          onWidthChange={setAiWidth}
          collapsedLabel="Assistent"
          onExpand={() => setAiOpen(true)}
          side="right"
        >
          <AiPanel onCollapse={() => setAiOpen(false)} />
        </ResizablePane>
      </div>
      {backstage && <Backstage />}
      <LinkPicker />
      <TagsPanel />
      <UpdateBanner />
      <ImportDialog />
    </div>
  )
}
