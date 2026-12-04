/**
 * Séparateur redimensionnable, horizontal ou vertical, avec position mémorisée.
 * Aucun reflow à l'interaction : une variable CSS est posée sur le conteneur, le navigateur
 * se charge de redimensionner les deux volets.
 */

import { h } from './dom'
import { rememberSeparator } from './message'

export interface SplitOptions {
  /** Clé de mémorisation (`repeater`, `detail`, `traffic`…). */
  at: string
  /** `x` : poignée verticale entre deux colonnes ; `y` : poignée horizontale entre deux lignes. */
  axis: 'x' | 'y'
  className?: string
  /**
   * Taille du premier volet en pixels (sinon mémorisée, sinon valeur CSS par défaut).
   * Pour `y`, c'est la hauteur du panneau *second* qui est mesurée (mouvements naturels :
   * tirer la poignée vers le bas agrandit le journal).
   */
  initial?: number
  /** Bornes en pixels. */
  min?: number
  max?: number
}

export interface SplitElement extends HTMLDivElement {
  __grip: HTMLElement
  /** Place deux volets autour de la poignée. */
  paint(before: Node, after: Node): void
}

export function splitter(options: SplitOptions): SplitElement {
  const { at, axis } = options
  const key = axis === 'x' ? '--split-x' : '--split-y'
  const handle = axis === 'x' ? 'split-handle vertical' : 'split-handle horizontal'
  const root = Object.assign(
    h('div', { class: `split ${axis === 'x' ? 'split-x' : 'split-y'}${options.className ? ` ${options.className}` : ''}` }),
    { __grip: null as unknown as HTMLElement, paint: (_before: Node, _after: Node) => {} },
  )
  root.style.setProperty('--split-min', `${options.min ?? 160}px`)
  root.style.setProperty('--split-max', `${options.max ?? 2000}px`)

  // `y` : la clé mémorise la hauteur du panneau du bas ; `initial` reste la position de la poignée.
  const storedKey = axis === 'y' ? `scorproxy.split.${at}.bottom` : `scorproxy.split.${at}`
  let saved: number | null = null
  try {
    const value = Number(localStorage.getItem(storedKey))
    saved = Number.isFinite(value) && value > 0 ? value : null
  } catch {
    saved = null
  }
  const initial = options.initial ?? saved
  if (initial) root.style.setProperty(key, `${initial}px`)

  root.__grip = h('div', {
    class: handle,
    attrs: { title: 'Glisser pour redimensionner (double-clic : réinitialiser)', role: 'separator', 'aria-orientation': axis === 'x' ? 'vertical' : 'horizontal', tabindex: '0' },
  })
  const grip = root.__grip

  let frame = 0
  grip.addEventListener('pointerdown', (event: PointerEvent) => {
    event.preventDefault()
    grip.setPointerCapture(event.pointerId)
    const rect = root.getBoundingClientRect()
    const min = options.min ?? 160
    const size = axis === 'x' ? rect.width : rect.height
    const current = parseFloat(getComputedStyle(root).getPropertyValue(key)) || (axis === 'y' ? size * 0.55 : size / 2)
    const start = axis === 'x' ? event.clientX : event.clientY
    const move = (move: PointerEvent) => {
      const position = axis === 'x' ? move.clientX : move.clientY
      // Une seule taille : celle du premier volet (`x`) ou du second (`y`).
      const raw = axis === 'y' ? size - (current + position - start) - 5 : current + position - start
      const next = Math.max(min, Math.min(size - min, raw))
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(() => root.style.setProperty(key, `${Math.round(next)}px`))
    }
    const up = () => {
      grip.removeEventListener('pointermove', move)
      grip.removeEventListener('pointerup', up)
      grip.removeEventListener('pointercancel', up)
      cancelAnimationFrame(frame)
      rememberSeparator(at, parseFloat(root.style.getPropertyValue(key)) || 0, axis)
    }
    grip.addEventListener('pointermove', move)
    grip.addEventListener('pointerup', up)
    grip.addEventListener('pointercancel', up)
  })
  grip.addEventListener('dblclick', () => {
    root.style.removeProperty(key)
    rememberSeparator(at, 0, axis)
  })
  root.paint = (before: Node, after: Node) => {
    root.replaceChildren(before, grip, after)
  }
  return root
}
