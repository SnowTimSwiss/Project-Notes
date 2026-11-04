/** Inline-SVG statt Icon-Font: die CSP verbietet Fremd-Hosts, und so bleiben die Symbole
 *  scharf und nehmen die Textfarbe des Buttons an (`currentColor`). */

import type { ShapeKind } from '@shared/types.js'

interface IconProps {
  size?: number
  className?: string
}

function svg(path: React.ReactNode, { size = 16, className }: IconProps): React.ReactElement {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {path}
    </svg>
  )
}

export const NotebookIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M4 2.5h7.5v11H4z" />
      <path d="M4 2.5a1.5 1.5 0 0 0-1.5 1.5v8A1.5 1.5 0 0 0 4 13.5" />
      <path d="M2.5 5.5H4M2.5 8H4M2.5 10.5H4" />
    </>,
    p
  )

/** Register mit Reiter — bewusst kein Ordner, damit man Abschnitt und Gruppe unterscheidet. */
export const SectionIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M3 3.5h10v9H3z" />
      <path d="M6 3.5v9" />
    </>,
    p
  )

export const PageIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M4 2.5h5l3 3v8H4z" />
      <path d="M9 2.5v3h3" />
    </>,
    p
  )

export const PenIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M11.5 2.5l2 2-7.5 7.5-3 1 1-3z" />
      <path d="M10 4l2 2" />
    </>,
    p
  )

export const MarkerIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M9.5 2.5l4 4-5 5H5l-1.5-1.5z" />
      <path d="M2.5 13.5h11" />
    </>,
    p
  )

export const EraserIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M6 12.5l-3-3 6-6 3 3-6 6z" />
      <path d="M6 12.5h7.5" />
    </>,
    p
  )

export const LassoIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M8 2.5c3 0 5.5 1.8 5.5 4S11 10.5 8 10.5 2.5 8.7 2.5 6.5 5 2.5 8 2.5z" strokeDasharray="2.4 2" />
      <path d="M5 10v1.5a2 2 0 0 0 2 2" />
    </>,
    p
  )

export const ImageIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M2.5 3.5h11v9h-11z" />
      <path d="M2.5 10l3-2.5 3 2.2 2.5-2 2.5 2.3" />
    </>,
    p
  )

export const TableIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M2.5 3.5h11v9h-11z" />
      <path d="M2.5 6.5h11M2.5 9.5h11M6.5 3.5v9" />
    </>,
    p
  )

export const LinkIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M6.8 9.2a2.6 2.6 0 0 0 3.7 0l2.2-2.2a2.6 2.6 0 0 0-3.7-3.7l-.9.9" />
      <path d="M9.2 6.8a2.6 2.6 0 0 0-3.7 0L3.3 9a2.6 2.6 0 0 0 3.7 3.7l.9-.9" />
    </>,
    p
  )

export const SearchIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <circle cx="7" cy="7" r="4" />
      <path d="M10 10l3.5 3.5" />
    </>,
    p
  )

export const PlusIcon = (p: IconProps = {}): React.ReactElement =>
  svg(<path d="M8 3.5v9M3.5 8h9" />, p)

export const TrashIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M3.5 4.5h9M6.5 4.5V3h3v1.5M5 4.5l.6 8.5h4.8l.6-8.5" />
    </>,
    p
  )

export const UndoIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M3 7.5h7a3 3 0 0 1 0 6H6" />
      <path d="M5.5 5L3 7.5 5.5 10" />
    </>,
    p
  )

export const RedoIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M13 7.5H6a3 3 0 0 0 0 6h4" />
      <path d="M10.5 5L13 7.5 10 10" />
    </>,
    p
  )

export const ArrowLeftIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M13 8H3.5" />
      <path d="M7 4L3 8l4 4" />
    </>,
    p
  )

export const MoonIcon = (p: IconProps = {}): React.ReactElement =>
  svg(<path d="M13 9.8A6 6 0 0 1 6.2 3a6 6 0 1 0 6.8 6.8z" />, p)

export const SunIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <circle cx="8" cy="8" r="3" />
      <path d="M8 1.5v1.8M8 12.7v1.8M1.5 8h1.8M12.7 8h1.8M3.4 3.4l1.3 1.3M11.3 11.3l1.3 1.3M12.6 3.4l-1.3 1.3M4.7 11.3l-1.3 1.3" />
    </>,
    p
  )

export const FolderIcon = (p: IconProps = {}): React.ReactElement =>
  svg(<path d="M2 4h4.5L8 5.8h6V13H2z" />, p)

export const InfoIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <circle cx="8" cy="8" r="5.5" />
      <path d="M8 7.2v3.6M8 5.2v.6" />
    </>,
    p
  )

export const AlignLeftIcon = (p: IconProps = {}): React.ReactElement =>
  svg(<path d="M2.5 4h11M2.5 7h7M2.5 10h11M2.5 13h7" />, p)

export const AlignCenterIcon = (p: IconProps = {}): React.ReactElement =>
  svg(<path d="M2.5 4h11M4.5 7h7M2.5 10h11M4.5 13h7" />, p)

export const AlignRightIcon = (p: IconProps = {}): React.ReactElement =>
  svg(<path d="M2.5 4h11M6.5 7h7M2.5 10h11M6.5 13h7" />, p)

export const BulletListIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M6 4h7.5M6 8h7.5M6 12h7.5" />
      <path d="M3 4h.01M3 8h.01M3 12h.01" strokeWidth={2} />
    </>,
    p
  )

export const NumberListIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M6.5 4h7M6.5 8h7M6.5 12h7" />
      <path d="M2.4 2.8h.8v2.6M2.2 7.2h1.4l-1.4 2h1.4M2.2 10.8h1.2v1.2H2.4v1.2h1.2" strokeWidth={1.1} />
    </>,
    p
  )

/** Kleine Vorschau einer Form für das Menüband — dieselbe Geometrie wie auf der Seite, nur klein. */
export const PaperclipIcon = (p: IconProps = {}): React.ReactElement =>
  svg(<path d="M10.5 4.2 5.6 9.1a1.7 1.7 0 0 0 2.4 2.4l4.9-4.9a3 3 0 0 0-4.3-4.3L3.9 7.2a4.4 4.4 0 0 0 6.2 6.2l2.6-2.6" />, p)

export const MicIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M8 2.5a2 2 0 0 1 2 2v3.5a2 2 0 0 1-4 0V4.5a2 2 0 0 1 2-2z" />
      <path d="M4.5 7.5a3.5 3.5 0 0 0 7 0" />
      <path d="M8 11v2.5M6 13.5h4" />
    </>,
    p
  )

/** Funkeln — das übliche Zeichen für „hier hilft ein Modell mit". */
export const SparkIcon = (p: IconProps = {}): React.ReactElement =>
  svg(
    <>
      <path d="M6.5 2.5 7.6 5.4 10.5 6.5 7.6 7.6 6.5 10.5 5.4 7.6 2.5 6.5 5.4 5.4z" />
      <path d="M11.5 9 12.2 10.8 14 11.5 12.2 12.2 11.5 14 10.8 12.2 9 11.5 10.8 10.8z" />
    </>,
    p
  )

export const ShapeGlyph = ({
  shape,
  size = 18
}: {
  shape: ShapeKind
  size?: number
}): React.ReactElement => {
  const body: Record<ShapeKind, React.ReactNode> = {
    rect: <rect x="2.5" y="3.5" width="11" height="9" />,
    rounded: <rect x="2.5" y="3.5" width="11" height="9" rx="2.5" />,
    ellipse: <ellipse cx="8" cy="8" rx="5.5" ry="4.5" />,
    triangle: <polygon points="8,3 13.5,13 2.5,13" />,
    diamond: <polygon points="8,2.5 13.5,8 8,13.5 2.5,8" />,
    line: <path d="M3 13L13 3" />,
    arrow: (
      <>
        <path d="M3 13L12.2 3.8" />
        <path d="M8.5 3.5H13V8" />
      </>
    )
  }
  return svg(body[shape], { size })
}
