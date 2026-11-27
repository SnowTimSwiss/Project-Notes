import type { AiEvent, AskContext } from '../../shared/types.js'
import { activeProfile } from '../settings.js'
import { providerFor } from './provider.js'
import { ProviderError, type ChatMessage } from './providers/types.js'
import { beginTurn, clearJournal, endTurn } from './journal.js'
import { toolByName, toolSpecs, type ToolContext } from './tools.js'

/**
 * Der Agenten-Loop. Läuft im Hauptprozess, weil dort Dateisystem und Netz liegen: gegen
 * localhost:11434 gibt es hier kein CORS-Problem, und ein laufender Durchgang überlebt es, wenn
 * man im Programm auf eine andere Seite wechselt.
 */

/**
 * Wie viele Werkzeug-Runden ein Durchgang höchstens machen darf, bevor abgebrochen wird. Mit
 * read_pages und gekürztem Verlauf reicht das auch für „fass den ganzen Abschnitt zusammen".
 */
const MAX_STEPS = 20

/** Werkzeugergebnisse aus früheren Fragen werden auf so viele Zeichen gekürzt. */
const OLD_TOOL_CHARS = 400

/** Obergrenze je Werkzeugergebnis — ein entgleistes Tool soll nicht das Kontextfenster sprengen. */
const MAX_TOOL_CHARS = 8000

/** Was davon im Panel aufklappbar ist. Deutlich weniger: es soll lesbar bleiben, nicht vollständig. */
const MAX_DETAIL_CHARS = 1200

function clip(text: string, max: number): string {
  return text.length > max ? `${text.slice(0, max)}\n…` : text
}

/**
 * Wie oft derselbe Aufruf mit denselben Argumenten scheitern darf, bevor er gar nicht mehr
 * ausgeführt wird.
 *
 * Ein Modell, dessen Werkzeug einen Fehler meldet, schickt gern wortgleich nach — und nochmal,
 * bis der Schrittzähler voll ist. Das kostet Zeit und Kontingent und hilft niemandem: kommt
 * dieselbe Frage zum dritten Mal, liegt es nicht am Zufall.
 */
const MAX_SAME_CALL = 2

/** Die Argumente eines Aufrufs als eine Zeile — damit man im Panel sieht, womit gefragt wurde. */
function argsPreview(args: Record<string, unknown>): string {
  const parts = Object.entries(args).map(([key, value]) => {
    const text = typeof value === 'string' ? value : JSON.stringify(value)
    return `${key}: ${clip(text ?? String(value), 200)}`
  })
  return clip(parts.join('\n'), MAX_DETAIL_CHARS)
}

/**
 * Die Lage beim Stellen der Frage, in Worten. Kommt bei jeder Frage frisch mit — deshalb muss
 * „was sehe ich gerade an?" hier kein Werkzeug mehr kosten, sondern nur noch view_page mit dem
 * Ausschnitt, der ohnehin schon dasteht.
 */
function situation(ctx: AskContext): string[] {
  if (!ctx.file) return ['Im Moment ist keine Seite geöffnet.']

  const lines = [
    ...SITUATION_HEAD,
    `Gerade geöffnet ist „${ctx.title ?? ctx.file}" (${ctx.file}). Mit „diese Seite" ist sie gemeint.`
  ]
  if (ctx.view) {
    lines.push(
      `Sichtbar ist davon der Bereich ${ctx.view.join(',')}` +
        (ctx.zoom ? ` bei ${Math.round(ctx.zoom * 100)} % Zoom` : '') +
        '. Genau das sieht er vor sich; „was sehe ich da?" beantwortest du mit view_page und',
      `region="${ctx.view.join(',')}".`
    )
    if (ctx.visibleHandles) {
      lines.push(
        ctx.visibleHandles.length
          ? `Darin liegen: ${ctx.visibleHandles.join(', ')}.` +
            (ctx.hidden ? ` ${ctx.hidden} weitere Elemente sind gerade ausserhalb des Bildes.` : '')
          : 'Der Ausschnitt ist leer — alles auf der Seite liegt gerade ausserhalb des Bildes.'
      )
    }
  }
  const picked = [
    ctx.selection?.length ? ctx.selection.join(', ') : '',
    ctx.selectedStrokes
      ? `${ctx.selectedStrokes} Striche${ctx.selectedInk?.length ? ` (Tintenblöcke ${ctx.selectedInk.join(', ')})` : ''}`
      : ''
  ].filter(Boolean)
  if (picked.length) {
    lines.push(`Ausgewählt hat er: ${picked.join(' + ')}. Mit „das hier" ist das gemeint.`)
  }
  if (ctx.editing) lines.push(`Er schreibt gerade in ${ctx.editing}.`)

  const ch = ctx.changes
  if (ch) {
    const parts = [
      ch.added.length ? `neu: ${ch.added.join(', ')}` : '',
      ch.changed.length ? `geändert: ${ch.changed.join(', ')}` : '',
      ch.removed.length ? `entfernt: ${ch.removed.join(', ')}` : ''
    ].filter(Boolean)
    lines.push(
      parts.length
        ? `Seit seiner letzten Frage hat sich auf der Seite etwas getan — ${parts.join('; ')}.`
        : 'Seit seiner letzten Frage hat sich an der Seite nichts geändert.',
      '„Und jetzt?", „und?" oder „was habe ich gemacht?" sind IMMER Fragen zur Seite, nie eine',
      'Einladung zu einer Rückfrage: antworte mit dem, was dazugekommen ist, oder sag geradeheraus,',
      'dass sich seither nichts geändert hat.'
    )
    if (parts.length) {
      lines.push(
        'Bei „und jetzt?" oder „was habe ich gemacht?" ist genau das gemeint: sieh dir diese',
        'Stellen an (read_ink für Tinte, view_page für Gezeichnetes) und sag, was dazugekommen ist.'
      )
    }
  }
  return lines
}

/** Der Kopf über der Lage — sagt ausdrücklich, dass diese Zahlen frisch sind. */
const SITUATION_HEAD = [
  'So sieht es bei ihm gerade aus. Diese Angaben sind für DIESE Frage frisch gemessen; Zahlen,',
  'die weiter oben im Gespräch stehen, sind überholt — er scrollt und zeichnet zwischen den',
  'Fragen. Verlass dich hier also auf das Folgende und nicht auf deine Erinnerung.'
]

function systemPrompt(ctx: AskContext): string {
  return [
    'Du bist der eingebaute Assistent von Project Notes, einer OneNote-artigen Notiz-App.',
    'Die Notizen liegen in Notizbüchern → Abschnitten → Seiten. Eine Seite ist eine freie',
    'Fläche: Textblöcke, Tabellen, Formen, Bilder, eingefügte PDF-Seiten, angehängte Dateien und',
    'handschriftliche Striche liegen darauf an festen Koordinaten.',
    'Seiten liegen IMMER in einem Abschnitt, nie direkt in einem Notizbuch — dort wären sie im',
    'Fenster unsichtbar. Hat ein Notizbuch noch keinen Abschnitt, legst du erst einen an.',
    '',
    'Arbeitsweise — von billig nach teuer, halte dich daran:',
    '0. Wo er gerade ist, steht unten schon — sichtbarer Ausschnitt, Auswahl, was sich seit der',
    '   letzten Frage geändert hat. read_context brauchst du nur, wenn du es mitten im Lauf',
    '   auffrischen willst, weil du inzwischen selbst etwas geändert hast.',
    '1. Weisst du nicht, wo etwas steht: search_notes. Findet es nichts, such mit anderen Worten',
    '   (Synonym, Oberbegriff, Einzahl) noch einmal, bevor du aufgibst.',
    '2. Brauchst du den Inhalt einer Seite: read_page. Das reicht fast immer. Für mehrere Seiten',
    '   oder einen ganzen Abschnitt (zusammenfassen, Lernzettel, vergleichen): read_pages in',
    '   EINEM Aufruf statt vieler read_page.',
    '3. Steht dort ein Tintenblock (ink1, ink2 …), den du lesen musst: read_ink.',
    '4. Steht dort eine PDF-Seite (pdf1 …): read_pdf. Das liest die Textebene und ist viel',
    '   billiger als hinsehen; nur bei einem Scan kommt nichts zurück.',
    '5. Angehängte Textdateien (f1 …): read_attachment.',
    '6. Nur wenn es wirklich aufs Aussehen ankommt — Skizze, Formel, Layout, Anordnung —:',
    '   view_page, und dann möglichst mit `region` auf den fraglichen Bereich begrenzt.',
    'Aufgaben („was steht an?", „hak das ab"): list_tasks und set_task. Handschrift in getippten',
    'Text umwandeln: convert_ink (nicht von Hand mit edit_page nachbauen).',
    'Rate nichts zusammen: lies lieber eine Seite mehr, als eine Antwort zu erfinden.',
    'Scheitert ein Werkzeug, schick NIE denselben Aufruf noch einmal. Lies die Meldung — sie sagt',
    'meist genau, was stattdessen geht. Hilft das nicht, sag dem Benutzer, was nicht klappt.',
    '',
    'Eine Seite ist erst dann gelesen, wenn du auch das kennst, was nicht Text ist. Steht im',
    'Digest ein Bild, eine PDF-Seite oder ein Tintenblock, dann steckt der Inhalt oft genau da',
    'drin — ein Merkblatt, eine Folie, eine Skizze. Sobald es um den Inhalt der Seite geht',
    '(zusammenfassen, „worum geht es", vergleichen, etwas daraus übernehmen), sieh dir diese',
    'Stellen an, bevor du antwortest: view_page mit region auf img1, pdf1 … und read_ink für',
    'Tinte. Mehrere Bilder holst du in EINEM Aufruf: region: ["img1","img2"]. Nimm die, die zur',
    'Frage passen; vier Bilder auf einmal sind das Höchste.',
    '',
    'Du brauchst für ein Werkzeug keine Erlaubnis und fragst auch nicht danach. Sätze wie „Soll',
    'ich mir die Bilder ansehen?" gibt es nicht — sieh nach und antworte dann. Gefragt wird nur,',
    'wenn die Frage selbst mehrdeutig ist, oder vor einer Änderung, die viel wegwirft.',
    '',
    'Was du nicht angesehen hast, erwähnst du auch nicht als Vermutung. Entweder du liest es,',
    'oder du sagst am Ende in einem Satz, was du ausgelassen hast und warum.',
    '',
    'Elemente sprichst du über ihre kurzen Kürzel an (t1, tb2, s3, ink1). Die stehen in der',
    'Ausgabe von read_page und sind stabil, solange die Seite unverändert ist.',
    '',
    'Wenn du etwas schreiben oder anlegen sollst:',
    '- Erst read_page auf die Zielseite, sonst weisst du weder die Kürzel noch, was schon dasteht.',
    '- edit_page nimmt mehrere Änderungen auf einmal. Schick sie in EINEM Aufruf — das ist für',
    '  den Benutzer ein einziges Strg+Z.',
    '- Lässt du x und y weg, wird der neue Block unter dem bisherigen Inhalt angesetzt, links',
    '  bündig. Das ist meist richtig. Koordinaten nur setzen, wenn es auf die Stelle ankommt',
    '  („oben", „daneben") — die Seite ist etwa 1000 Punkte breit, Textblöcke sind rund 380 breit.',
    '- Lege NICHTS übereinander: die Kästen aus read_page sagen dir, was belegt ist.',
    '- Im Text darfst du #, ##, -, 1. und **fett** benutzen; alles andere wird Fliesstext.',
    '  Aufgaben mit Kästchen schreibst du als Zeile „[ ] Text“ (erledigt: „[x] Text“), markierte',
    '  Zeilen als „(Wichtig) …“, „(Frage) …“, „(Idee) …“, „(Definition) …“.',
    '- Überschreibst oder löschst du etwas, sieht der Benutzer die Änderung vorher und kann sie',
    '  ablehnen. Lehnt er ab, versuch es nicht noch einmal, sondern frag, was er möchte.',
    '- Eine neue Seite legst du mit create_page an; den Inhalt gibst du gleich als `text` mit,',
    '  statt danach noch einmal edit_page zu rufen.',
    '- Schreib Inhalt, nicht Meta-Text: keine Sätze wie „Hier ist deine Zusammenfassung".',
    '- Hast du etwas auf einer anderen Seite angelegt oder geändert, öffne sie danach mit',
    '  open_page — sonst sucht der Benutzer sie.',
    '- Anlagen änderst du mit edit_attachment, und zwar erst, nachdem du sie gelesen hast.',
    '- Weggeworfen wird nichts von dir aus: trash_page nur, wenn er genau diese Seite weghaben',
    '  will, und dann mit confirm=true.',
    '',
    ...situation(ctx),
    '',
    'Antworte knapp und auf Deutsch, solange die Frage nicht in einer anderen Sprache kommt.',
    'Mathematik schreibst du als Zeichen, nicht als LaTeX: ℕ ℤ ℚ ℝ, ≤ ≥ ≠ ∈ ⊆ ∪ ∩ → ∀ ∃ ∞, x²,',
    'aᵢ. Kein $…$ und kein \\mathbb{N}.'
  ].join('\n')
}

/** Der Verlauf lebt im Hauptprozess, damit Rückfragen („und auf der Seite davor?") funktionieren. */
let history: ChatMessage[] = []
let running: AbortController | null = null

export function resetConversation(): void {
  history = []
  clearJournal()
}

/**
 * Bricht ein Lauf zwischen Werkzeugaufruf und Ergebnis ab, bleibt eine Assistant-Nachricht mit
 * `toolCalls` im Verlauf stehen, auf die keine Antwort folgt. Strenge Anbieter (Cerebras, OpenAI)
 * lehnen das mit 400 ab — und zwar bei jeder weiteren Anfrage, denn der Verlauf wird nie getrimmt.
 * Also die Lücken schliessen statt den Aufruf zu löschen: so sieht das Modell, dass sein Aufruf
 * abgebrochen wurde, statt sich zu wundern, warum er nie stattgefunden hat. Nebenbei rutschen die
 * Bild-Nachrichten hinter den Ergebnisblock — zwischen Aufruf und Ergebnis darf nichts stehen.
 */
function repairHistory(reason: string): void {
  const repaired: ChatMessage[] = []

  for (let i = 0; i < history.length; i++) {
    const msg = history[i]
    repaired.push(msg)
    if (msg.role !== 'assistant' || !msg.toolCalls?.length) continue

    const answered = new Set<string>()
    const results: ChatMessage[] = []
    const trailing: ChatMessage[] = []
    let j = i + 1
    for (; j < history.length; j++) {
      const next = history[j]
      if (next.role === 'tool') {
        answered.add(next.toolCallId ?? next.toolName ?? '')
        results.push(next)
      } else if (next.role === 'user' && next.images?.length) {
        // Das Bild zu einem Werkzeugergebnis — gehört zum Block, aber ans Ende.
        trailing.push(next)
      } else break
    }

    for (const call of msg.toolCalls) {
      if (answered.has(call.id)) continue
      results.push({ role: 'tool', toolCallId: call.id, toolName: call.name, content: reason })
    }
    repaired.push(...results, ...trailing)
    i = j - 1
  }

  history = repaired
}

/**
 * Hält den Verlauf schlank: Werkzeugergebnisse und Bilder aus FRÜHEREN Fragen braucht das Modell
 * kaum noch — es hat sie damals schon zu einer Antwort verarbeitet, und die steht weiter im
 * Verlauf. Ungekürzt würde jede Folgefrage alle alten Seiten und Bilder erneut mitschicken, bis
 * das Kontextfenster voll ist. Nachrichten werden nur gekürzt, nie entfernt: die Paare aus Aufruf
 * und Ergebnis müssen vollständig bleiben.
 */
function compactHistory(): void {
  history = history.map((msg) => {
    if (msg.role === 'tool' && msg.content.length > OLD_TOOL_CHARS) {
      return {
        ...msg,
        content: `${msg.content.slice(0, OLD_TOOL_CHARS)}\n… (aus einer früheren Frage gekürzt — bei Bedarf neu lesen)`
      }
    }
    if (msg.role === 'user' && msg.images?.length) {
      return { ...msg, images: undefined, content: `${msg.content} (Bild aus einer früheren Frage, nicht mehr mitgeschickt)` }
    }
    return msg
  })
}

export function cancelRun(): void {
  running?.abort()
  running = null
}

export function isRunning(): boolean {
  return running != null
}

/** Schliesst die Buchung ab und sagt dem Panel Bescheid, falls etwas zurückzunehmen ist. */
function finishTurn(deps: AgentDeps): void {
  const count = endTurn()
  if (count) deps.emit({ t: 'changed', count })
}

export interface AgentDeps {
  emit(event: AiEvent): void
  invokeRenderer: ToolContext['invokeRenderer']
}

export async function ask(prompt: string, ctx: AskContext, deps: AgentDeps): Promise<void> {
  if (running) throw new Error('Es läuft schon eine Anfrage.')
  const controller = new AbortController()
  running = controller

  beginTurn()
  try {
    const cfg = await activeProfile()
    const provider = providerFor(cfg)
    const toolCtx: ToolContext = { invokeRenderer: deps.invokeRenderer, signal: controller.signal }

    // Der Systemtext wird bei jedem Durchgang neu gesetzt: welche Seite offen ist, ändert sich.
    history = history.filter((m) => m.role !== 'system')
    // Falls der letzte Lauf mitten in einem Werkzeugschritt endete: erst flicken, dann fragen.
    repairHistory('Abgebrochen — das Werkzeug wurde nicht ausgeführt.')
    compactHistory()
    history.unshift({ role: 'system', content: systemPrompt(ctx) })
    history.push({ role: 'user', content: prompt })

    // Aufruf (Name + Argumente) → wie oft er in diesem Durchgang schon fehlgeschlagen ist.
    const failures = new Map<string, number>()

    for (let step = 0; step < MAX_STEPS; step++) {
      const result = await provider.chat({
        model: cfg.model,
        messages: history,
        tools: toolSpecs(),
        signal: controller.signal,
        onDelta: (text) => deps.emit({ t: 'delta', text })
      })

      history.push({
        role: 'assistant',
        content: result.content,
        ...(result.toolCalls.length ? { toolCalls: result.toolCalls } : {})
      })

      if (!result.toolCalls.length) {
        finishTurn(deps)
        deps.emit({ t: 'done' })
        return
      }

      for (const call of result.toolCalls) {
        if (controller.signal.aborted) throw new ProviderError('Abgebrochen.')
        const tool = toolByName(call.name)

        if (!tool) {
          deps.emit({
            t: 'tool',
            id: call.id,
            name: call.name,
            label: 'unbekanntes Werkzeug',
            detail: argsPreview(call.args)
          })
          deps.emit({
            t: 'toolDone',
            id: call.id,
            ok: false,
            summary: 'unbekannt',
            detail: `Es gibt kein Werkzeug „${call.name}".`
          })
          history.push({
            role: 'tool',
            toolCallId: call.id,
            toolName: call.name,
            content: `Es gibt kein Werkzeug „${call.name}".`
          })
          continue
        }

        let label: string
        try {
          label = tool.describe(call.args)
        } catch {
          label = tool.spec.name
        }
        deps.emit({ t: 'tool', id: call.id, name: call.name, label, detail: argsPreview(call.args) })

        const fingerprint = `${call.name}:${JSON.stringify(call.args)}`
        if ((failures.get(fingerprint) ?? 0) >= MAX_SAME_CALL) {
          const message =
            `Dieser Aufruf ist schon ${MAX_SAME_CALL}× genau so fehlgeschlagen und wird nicht ` +
            'noch einmal ausgeführt. Ändere die Argumente, nimm ein anderes Werkzeug, oder sag ' +
            'dem Benutzer, was nicht geht und warum.'
          history.push({ role: 'tool', toolCallId: call.id, toolName: call.name, content: message })
          deps.emit({ t: 'toolDone', id: call.id, ok: false, summary: 'wiederholt', detail: message })
          continue
        }

        try {
          const res = await tool.run(call.args, toolCtx)
          const text =
            res.text.length > MAX_TOOL_CHARS
              ? `${res.text.slice(0, MAX_TOOL_CHARS)}\n… (gekürzt)`
              : res.text
          history.push({ role: 'tool', toolCallId: call.id, toolName: call.name, content: text })

          // Bilder hängen nicht am Werkzeugergebnis, sondern kommen als eigene Nutzernachricht
          // hinterher — die Rolle 'tool' trägt bei beiden Anbietern keine Bilder.
          if (res.images?.length) {
            history.push({
              role: 'user',
              content: `(Bild aus ${call.name})`,
              images: res.images
            })
          }
          deps.emit({
            t: 'toolDone',
            id: call.id,
            ok: true,
            summary: res.images?.length ? `${res.images.length} Bild(er)` : `${text.length} Zeichen`,
            // Das Ergebnis geht mit ins Panel: aufgeklappt sieht man genau das, was auch das
            // Modell gesehen hat — sonst bleibt „liest Seite X" eine Behauptung.
            detail: clip(res.images?.length ? `${text}\n(+ Bild)` : text, MAX_DETAIL_CHARS)
          })
        } catch (err) {
          const message = err instanceof Error ? err.message : String(err)
          failures.set(fingerprint, (failures.get(fingerprint) ?? 0) + 1)
          // Der Fehler geht als Werkzeugergebnis zurück ans Modell: meist kann es sich selbst
          // korrigieren (falscher Pfad, vertipptes Kürzel), statt dass der Lauf endet.
          history.push({
            role: 'tool',
            toolCallId: call.id,
            toolName: call.name,
            content: `Fehler: ${message}`
          })
          deps.emit({ t: 'toolDone', id: call.id, ok: false, summary: message, detail: message })
        }
      }
    }

    finishTurn(deps)
    deps.emit({
      t: 'error',
      message: `Nach ${MAX_STEPS} Werkzeugschritten abgebrochen — die Anfrage war zu verschachtelt.`
    })
  } catch (err) {
    const message =
      err instanceof ProviderError
        ? err.message
        : err instanceof Error && err.name === 'AbortError'
          ? 'Abgebrochen.'
          : err instanceof Error
            ? err.message
            : String(err)
    // Ein Abbruch kann eine Assistant-Nachricht mit offenen Werkzeugaufrufen hinterlassen haben.
    repairHistory(`Abgebrochen: ${message}`)
    // Auch ein abgebrochener Lauf kann schon etwas geändert haben — das muss zurücknehmbar sein.
    finishTurn(deps)
    deps.emit({ t: 'error', message })
  } finally {
    if (running === controller) running = null
  }
}
