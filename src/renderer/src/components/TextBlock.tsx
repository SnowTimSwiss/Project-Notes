import { useEffect, useRef, useState } from 'react'
import type { TextElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { sanitizeHtml } from '../util/sanitize.js'
import { saveSelectionNow } from '../util/richtext.js'
import { startGroupDrag } from '../util/groupDrag.js'
import { followNoteLink } from '../util/notelink.js'
import { isWebHref, normalizeUrl } from '../util/weblink.js'
import { autoFormatList, exitEmptyListItem, indentSelection } from '../util/lists.js'
import { endTagRun, reopenAfterParagraph, toggleTodo } from '../util/tags.js'

interface Props {
  el: TextElement
  selected: boolean
  editing: boolean
}

export function TextBlock({ el, selected, editing }: Props): React.ReactElement {
  const body = useRef<HTMLDivElement>(null)
  const snapshot = useRef<string>(el.html)
  const syncTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  // Frisch per Klick angelegter Block: erst nur der blinkende Cursor, keine Kastenoptik — die
  // kommt erst mit dem ersten getippten Buchstaben, damit ein Fehlklick nicht wie ein Textfeld
  // aussieht. Einmal gekippt bleibt es so, auch wenn wieder alles gelöscht wird.
  const [pending, setPending] = useState(!el.html)
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const setSelection = useStore((s) => s.setSelection)
  const setEditing = useStore((s) => s.setEditing)
  const setLinkPicker = useStore((s) => s.setLinkPicker)

  // Uncontrolled: der Inhalt wird nur von außen gesetzt, wenn gerade nicht getippt wird —
  // sonst würde der Cursor bei jedem Tastendruck springen.
  useEffect(() => {
    const node = body.current
    if (!node || editing) return
    const safe = sanitizeHtml(el.html)
    if (node.innerHTML !== safe) node.innerHTML = safe
  }, [el.html, editing])

  useEffect(() => {
    if (editing) body.current?.focus()
  }, [editing])

  const onFocus = (): void => {
    snapshot.current = body.current?.innerHTML ?? ''
    setEditing(el.id)
    setSelection([el.id])
  }

  // Getipptes läuft laufend in den Store, sonst speichert das Autosave den Stand von vorher —
  // beim Schließen mitten im Satz wäre der Text verloren. Der Undo-Eintrag entsteht erst bei blur.
  const onInput = (e: React.FormEvent<HTMLDivElement>): void => {
    if (pending && body.current?.textContent) setPending(false)
    if ((e.nativeEvent as InputEvent).inputType === 'insertParagraph' && body.current) {
      reopenAfterParagraph(body.current)
    }
    // „- “ / „1. “ am Zeilenanfang werden zur Liste.
    const inputType = (e.nativeEvent as InputEvent).inputType
    if (inputType === 'insertText' && (e.nativeEvent as InputEvent).data === ' ') autoFormatList()
    // „@“ ist der Einstieg in eine Verknüpfung — wie eine Erwähnung in einem Chat.
    if ((e.nativeEvent as InputEvent).data === '@') {
      // Die Schreibmarke jetzt merken, nicht später: selectionchange feuert in Chromium erst am
      // Ende der Aufgabe — bis dahin hat der Picker den Fokus, und gemerkt wäre die Stelle VOR
      // dem @. Genau daher blieb das @ stehen (und ein Zeichen davor verschwand).
      saveSelectionNow()
      setLinkPicker({ fromAt: true })
    }
    if (syncTimer.current) clearTimeout(syncTimer.current)
    syncTimer.current = setTimeout(() => {
      const node = body.current
      if (node) patchEl(el.id, { html: sanitizeHtml(node.innerHTML) })
    }, 400)
  }

  const onBlur = (): void => {
    if (syncTimer.current) clearTimeout(syncTimer.current)
    const node = body.current
    if (!node) return
    const html = sanitizeHtml(node.innerHTML)
    setEditing(null)

    // Leere Blöcke verschwinden wieder — sonst sammelt jeder Fehlklick Müll an.
    if (!node.textContent?.trim()) {
      commit([{ t: 'delEl', el }])
      return
    }
    if (html === snapshot.current) return
    commit([{ t: 'updEl', id: el.id, before: { html: snapshot.current }, after: { html } }])
  }

  // Tab rückt ein statt den Fokus weiterzureichen — im Text erwartet man das so, und ohne
  // eigenen Griff springt der Fokus aus dem Block heraus.
  const onKeyDown = (e: React.KeyboardEvent): void => {
    if (e.key === 'Enter' && !e.shiftKey && body.current && endTagRun(body.current, e)) return
    if (e.key === 'Enter' && !e.shiftKey && body.current && exitEmptyListItem(body.current, e)) return
    if (e.key !== 'Tab') return
    e.preventDefault()
    e.stopPropagation()
    indentSelection(e.shiftKey ? -1 : 1)
  }

  const onPaste = (e: React.ClipboardEvent): void => {
    e.preventDefault()
    const html = e.clipboardData.getData('text/html')
    const text = e.clipboardData.getData('text/plain')
    const url = normalizeUrl(text)
    if (url && !html.includes('<a ')) {
      // Eine eingefügte Adresse wird gleich zum Link.
      const esc = (s: string): string => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;')
      document.execCommand('insertHTML', false, `<a href="${esc(url)}">${esc(text.trim())}</a>&nbsp;`)
    } else if (html) document.execCommand('insertHTML', false, sanitizeHtml(html))
    else document.execCommand('insertText', false, text)
  }

  // Eine Verknüpfung soll sich anfühlen wie ein Link: ein Klick öffnet das Ziel, statt nur den
  // Cursor hineinzusetzen. Zum Bearbeiten des Linktextes reicht der Cursor daneben.
  const onClick = (e: React.MouseEvent): void => {
    const anchor = (e.target as HTMLElement).closest('a')
    const href = anchor?.getAttribute('href')
    if (href && isWebHref(href)) {
      // Ohne diesen Griff passiert in einem editierbaren Feld gar nichts. window.open landet im
      // Hauptprozess (setWindowOpenHandler) und öffnet den Standardbrowser.
      e.preventDefault()
      window.open(href, '_blank')
      return
    }
    if (!href?.startsWith('note://')) return
    e.preventDefault()
    void followNoteLink(href)
  }

  // Das Kästchen einer Aufgabe liegt im linken Rand der Zeile (siehe .text-block-body [data-tag]).
  // Ein Klick darauf hakt ab, ohne den Textblock in den Bearbeitungsmodus zu setzen.
  const onMouseDown = (e: React.MouseEvent): void => {
    if (e.button !== 0) return
    const line = e.target as HTMLElement
    const tag = line.getAttribute?.('data-tag')
    if ((tag !== 'todo' && tag !== 'done') || e.nativeEvent.offsetX > 24) return
    e.preventDefault()
    e.stopPropagation()
    const node = body.current
    if (!node || !toggleTodo(line)) return
    const html = sanitizeHtml(node.innerHTML)
    if (editing) {
      patchEl(el.id, { html })
    } else {
      commit([{ t: 'updEl', id: el.id, before: { html: el.html }, after: { html } }])
    }
  }

  const startDrag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen') return
    e.stopPropagation()
    startGroupDrag(e, el.id, useStore.getState().viewport.zoom)
  }

  const startResize = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen') return
    e.stopPropagation()
    const before = { w: el.w }
    const originX = e.clientX
    let latest = before

    const zoom = useStore.getState().viewport.zoom

    const move = (ev: PointerEvent): void => {
      latest = { w: Math.max(120, before.w + (ev.clientX - originX) / zoom) }
      patchEl(el.id, latest)
    }
    const up = (): void => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', up)
      if (latest.w !== before.w) commit([{ t: 'updEl', id: el.id, before, after: latest }])
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', up)
  }

  return (
    <div
      className={`text-block${selected ? ' is-selected' : ''}${editing ? ' is-editing' : ''}${pending ? ' is-pending' : ''}`}
      style={{ left: el.x, top: el.y, width: el.w, zIndex: el.z }}
      data-el-id={el.id}
    >
      <div className="text-block-handle" onPointerDown={startDrag} title="Verschieben" />
      <div
        ref={body}
        className="text-block-body"
        contentEditable
        suppressContentEditableWarning
        spellCheck
        onFocus={onFocus}
        onBlur={onBlur}
        onInput={onInput}
        onKeyDown={onKeyDown}
        onClick={onClick}
        onMouseDown={onMouseDown}
        onPaste={onPaste}
      />
      <div className="text-block-resize" onPointerDown={startResize} title="Breite ändern" />
    </div>
  )
}
