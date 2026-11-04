import { useRef } from 'react'
import type { AudioElement } from '@shared/types.js'
import { useStore } from '../store.js'
import { assetUrl } from '../util/insert.js'
import { AUDIO_BOX } from '@shared/elements.js'
import { startGroupDrag } from '../util/groupDrag.js'
import { MicIcon } from './icons.js'

interface Props {
  el: AudioElement
  sectionPath: string
  selected: boolean
  zoom: number
}

function formatDate(iso: string): string {
  return new Date(iso).toLocaleString('de-CH', {
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit'
  })
}

function formatDuration(seconds: number): string {
  const m = Math.floor(seconds / 60)
  const s = Math.round(seconds % 60)
  return `${m}:${s.toString().padStart(2, '0')}`
}

/**
 * Eine in der App aufgenommene Tonspur — anders als FileBlock öffnet sie sich nicht extern,
 * sondern spielt direkt auf der Seite über den nativen <audio>-Player.
 */
export function AudioBlock({ el, sectionPath, selected, zoom }: Props): React.ReactElement {
  const selection = useStore((s) => s.selection)
  const setSelection = useStore((s) => s.setSelection)
  const player = useRef<HTMLAudioElement>(null)

  // MediaRecorder schreibt WebM ohne Dauer im Header (die steht erst fest, wenn die Aufnahme
  // vorbei ist — geschrieben wird aber von vorne). Chromium meldet deshalb duration = Infinity:
  // die Zeitanzeige bleibt leer und die Fortschrittsleiste lässt sich nicht ziehen. Einmal ans
  // (unbekannte) Ende springen zwingt den Decoder, die Datei bis zum letzten Cluster zu lesen
  // und die echte Dauer zu bestimmen; danach zurück auf Anfang.
  const fixDuration = (): void => {
    const audio = player.current
    if (!audio || Number.isFinite(audio.duration)) return
    const onSeeked = (): void => {
      audio.removeEventListener('seeked', onSeeked)
      audio.currentTime = 0
    }
    audio.addEventListener('seeked', onSeeked)
    audio.currentTime = 1e101
  }

  const drag = (e: React.PointerEvent): void => {
    // Der Player selbst (Play-Knopf, Fortschrittsleiste) braucht seine eigenen Klicks.
    if (e.target !== e.currentTarget && (e.target as HTMLElement).closest('audio')) return
    if (e.pointerType === 'pen' || e.button !== 0) return
    e.stopPropagation()
    if (!selection.includes(el.id)) setSelection([el.id])
    startGroupDrag(e, el.id, zoom)
  }

  return (
    <div
      className={`audio-block${selected ? ' is-selected' : ''}`}
      style={{ left: el.x, top: el.y, width: AUDIO_BOX.w, height: AUDIO_BOX.h, zIndex: el.z }}
      data-el-id={el.id}
      onPointerDown={drag}
    >
      <div className="audio-block-head">
        <MicIcon size={16} />
        <span>
          Aufnahme · {formatDuration(el.duration)} · {formatDate(el.created)}
        </span>
      </div>
      {/* preload="metadata" statt "none": sonst läuft die Dauer-Korrektur erst, wenn jemand auf
          Play drückt — und bis dahin zeigt der Player eine kaputte Leiste. */}
      <audio
        ref={player}
        controls
        preload="metadata"
        src={assetUrl(sectionPath, el.asset)}
        onLoadedMetadata={fixDuration}
      />
    </div>
  )
}
