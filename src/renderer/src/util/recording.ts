/**
 * Reine Mikrofon-Handhabung über die Web-APIs (getUserMedia/MediaRecorder) — die Anbindung an
 * Store und Vault (wohin die Bytes wandern, welches Element daraus entsteht) sitzt in store.ts,
 * genau wie pdfElements() in insert.ts nur das Rastern kann und store.ts das Einfügen.
 */

const MIME_CANDIDATES = ['audio/webm;codecs=opus', 'audio/webm']

function pickMimeType(): string | undefined {
  return MIME_CANDIDATES.find((t) => MediaRecorder.isTypeSupported(t))
}

export interface RecordingHandle {
  /** Beendet die Aufnahme, gibt das Mikrofon frei und liefert die fertigen Bytes samt Endung. */
  stop(): Promise<{ bytes: Uint8Array; ext: string }>
}

/** Startet die Mikrofonaufnahme. Wirft, wenn kein Mikrofon erreichbar ist oder die Freigabe fehlt. */
export async function beginRecording(): Promise<RecordingHandle> {
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true })
  const recorder = new MediaRecorder(stream, { mimeType: pickMimeType() })
  const chunks: Blob[] = []
  recorder.ondataavailable = (e): void => {
    if (e.data.size) chunks.push(e.data)
  }
  // Timeslice statt nur beim Stoppen ein einziges dataavailable — hält den Speicher als viele
  // kleine Blobs statt eines wachsenden, und der letzte Chunk vor einem Absturz ist nie älter
  // als eine Sekunde.
  recorder.start(1000)

  return {
    async stop(): Promise<{ bytes: Uint8Array; ext: string }> {
      await new Promise<void>((resolveStop) => {
        recorder.addEventListener('stop', () => resolveStop(), { once: true })
        recorder.stop()
      })
      stream.getTracks().forEach((t) => t.stop())
      const mime = recorder.mimeType || 'audio/webm'
      const ext = mime.split('/')[1]?.split(';')[0] || 'webm'
      const blob = new Blob(chunks, { type: mime })
      return { bytes: new Uint8Array(await blob.arrayBuffer()), ext }
    }
  }
}
