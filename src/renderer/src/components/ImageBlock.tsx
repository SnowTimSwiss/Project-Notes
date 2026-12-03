import type { ImageElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { assetUrl } from '../util/insert.js'
import { startGroupDrag } from '../util/groupDrag.js'

interface Props {
  el: ImageElement
  sectionPath: string
  selected: boolean
}

export function ImageBlock({ el, sectionPath, selected }: Props): React.ReactElement {
  const commit = useStore((s) => s.commit)
  const patchEl = useStore((s) => s.patchEl)
  const setSelection = useStore((s) => s.setSelection)

  const drag = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    // Ist das Bild schon Teil einer Mehrfachauswahl, bleibt die Gruppe erhalten (sonst würde
    // jeder Griff die Auswahl sofort auf sich allein zurücksetzen).
    if (!useStore.getState().selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, useStore.getState().viewport.zoom)
  }

  const resize = (e: React.PointerEvent): void => {
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    const before = { w: el.w, h: el.h }
    const ratio = el.h / el.w
    const originX = e.clientX
    let latest = before

    const zoom = useStore.getState().viewport.zoom

    const move = (ev: PointerEvent): void => {
      const w = Math.max(60, before.w + (ev.clientX - originX) / zoom)
      latest = { w: Math.round(w), h: Math.round(w * ratio) }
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
      className={`image-block${selected ? ' is-selected' : ''}`}
      style={{ left: el.x, top: el.y, width: el.w, height: el.h, zIndex: el.z }}
      data-el-id={el.id}
      onPointerDown={drag}
    >
      <img src={assetUrl(sectionPath, el.asset)} alt="" draggable={false} loading="lazy" decoding="async" />
      <div className="image-block-resize" onPointerDown={resize} title="Grösse ändern" />
    </div>
  )
}
