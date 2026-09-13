import type { PageElement } from '@shared/types.js'

/** Anlagen haben keine eigene Größe — sie sind ein Etikett, kein Bild. */
export const FILE_BOX = { w: 250, h: 52 }

/**
 * Grobe Bounding-Box eines Elements in Seitenkoordinaten. Text und Tabellen wachsen mit ihrem
 * Inhalt, ihre Höhe steht nirgends im Modell — dafür wird geschätzt. Reicht für Lasso-Treffer und
 * die gemeinsame Auswahlbox; pixelgenau misst nur das DOM.
 */
export function elementBox(el: PageElement): { w: number; h: number } {
  switch (el.kind) {
    case 'table':
      return { w: el.colWidths.reduce((a, b) => a + b, 0), h: el.rows.length * 34 }
    case 'image':
    case 'pdf':
    case 'shape':
      return { w: el.w, h: el.h }
    case 'text':
      return { w: el.w, h: 60 }
    case 'file':
      return FILE_BOX
  }
}
