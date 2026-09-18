import type { ReactNode } from 'react'
import { mathToUnicode } from './mathText.js'

/**
 * Das bisschen Markdown, das ein Modell im Chat benutzt — als React-Knoten, nicht als HTML.
 *
 * Bewusst kein Parser aus dem Netz und kein `dangerouslySetInnerHTML`: was hier hereinkommt, hat
 * ein Sprachmodell geschrieben, und der einzige Weg, bei dem garantiert kein Markup entstehen
 * kann, ist der, auf dem nie eine HTML-Zeichenkette gebaut wird. Für Text, der in eine *Seite*
 * geschrieben wird, gibt es die Entsprechung in shared/markup.ts.
 */

/** **fett**, *kursiv*, `code` — der Rest bleibt Text. */
function inline(raw: string, keyBase: string): ReactNode[] {
  const text = mathToUnicode(raw)
  const out: ReactNode[] = []
  const pattern = /(\*\*[^*]+\*\*|`[^`]+`|(?<![*\w])\*[^*\n]+\*(?!\*))/g
  let last = 0
  let match: RegExpExecArray | null
  let i = 0

  while ((match = pattern.exec(text))) {
    if (match.index > last) out.push(text.slice(last, match.index))
    const token = match[0]
    const key = `${keyBase}-${i++}`
    if (token.startsWith('**')) out.push(<b key={key}>{token.slice(2, -2)}</b>)
    else if (token.startsWith('`')) out.push(<code key={key}>{token.slice(1, -1)}</code>)
    else out.push(<i key={key}>{token.slice(1, -1)}</i>)
    last = match.index + token.length
  }
  if (last < text.length) out.push(text.slice(last))
  return out
}

interface Block {
  k: 'p' | 'h1' | 'h2' | 'h3' | 'ul' | 'ol' | 'code' | 'hr'
  lines: string[]
}

/**
 * Zeilen → Blöcke. Läuft strikt von oben nach unten und ohne Rückgriff, damit auch ein noch
 * unfertiger Strom (die Antwort tropft ja Zeichen für Zeichen herein) jederzeit etwas Sinnvolles
 * ergibt: ein nicht geschlossener Codeblock bleibt eben ein Codeblock.
 */
function blocksOf(text: string): Block[] {
  const blocks: Block[] = []
  let fence = false

  for (const raw of text.replace(/\r\n?/g, '\n').split('\n')) {
    const line = raw.trimEnd()
    const last = blocks.at(-1)

    if (/^\s*```/.test(line)) {
      if (fence) fence = false
      else {
        fence = true
        blocks.push({ k: 'code', lines: [] })
      }
      continue
    }
    if (fence) {
      if (last?.k === 'code') last.lines.push(raw)
      continue
    }

    if (!line.trim()) continue
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(line.trim())) {
      blocks.push({ k: 'hr', lines: [] })
      continue
    }

    const heading = /^(#{1,3})\s+(.*)$/.exec(line.trim())
    if (heading) {
      blocks.push({ k: `h${heading[1].length}` as Block['k'], lines: [heading[2]] })
      continue
    }

    const bullet = /^\s*[-*+]\s+(.*)$/.exec(line)
    if (bullet) {
      if (last?.k === 'ul') last.lines.push(bullet[1])
      else blocks.push({ k: 'ul', lines: [bullet[1]] })
      continue
    }

    const numbered = /^\s*\d+[.)]\s+(.*)$/.exec(line)
    if (numbered) {
      if (last?.k === 'ol') last.lines.push(numbered[1])
      else blocks.push({ k: 'ol', lines: [numbered[1]] })
      continue
    }

    // Fortlaufender Absatz: harte Umbrüche innerhalb eines Absatzes sind im Chat gemeint.
    if (last?.k === 'p') last.lines.push(line.trim())
    else blocks.push({ k: 'p', lines: [line.trim()] })
  }

  return blocks
}

export function renderMarkdown(text: string): ReactNode {
  return blocksOf(text).map((block, i) => {
    const key = `b${i}`
    switch (block.k) {
      case 'h1':
        return <h4 key={key}>{inline(block.lines[0], key)}</h4>
      case 'h2':
      case 'h3':
        return <h5 key={key}>{inline(block.lines[0], key)}</h5>
      case 'hr':
        return <hr key={key} />
      case 'code':
        return (
          <pre key={key}>
            <code>{block.lines.join('\n')}</code>
          </pre>
        )
      case 'ul':
        return (
          <ul key={key}>
            {block.lines.map((line, j) => (
              <li key={j}>{inline(line, `${key}-${j}`)}</li>
            ))}
          </ul>
        )
      case 'ol':
        return (
          <ol key={key}>
            {block.lines.map((line, j) => (
              <li key={j}>{inline(line, `${key}-${j}`)}</li>
            ))}
          </ol>
        )
      default:
        return (
          <p key={key}>
            {block.lines.map((line, j) => (
              <span key={j}>
                {j > 0 && <br />}
                {inline(line, `${key}-${j}`)}
              </span>
            ))}
          </p>
        )
    }
  })
}
