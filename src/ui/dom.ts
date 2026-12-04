/**
 * Fabriques DOM. `h(tag, options, ...enfants)` crée un élément ; le texte est échappé par
 * construction (seul `html` permet du balisage, réservé aux snippets internes).
 * Les icônes viennent de Lucide (tracés + cercles + polylignes).
 */

import * as L from 'lucide'

type Child = Node | string | number | null | undefined | false
type Events = Partial<Record<keyof HTMLElementEventMap, (event: Event) => void>>

export interface Options {
  class?: string
  attrs?: Record<string, unknown>
  on?: Events
  html?: string
}

function append(parent: Node, children: Child[]) {
  for (const child of children) {
    if (child == null || child === false) continue
    parent.appendChild(child instanceof Node ? child : document.createTextNode(String(child)))
  }
}

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  options: Options = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag)
  if (options.class) element.className = options.class
  for (const [key, value] of Object.entries(options.attrs ?? {})) {
    if (value == null || value === false) continue
    if (key === 'value' && element instanceof HTMLInputElement) {
      element.value = String(value)
    } else if (key === 'checked' && element instanceof HTMLInputElement) {
      element.checked = Boolean(value)
    } else if (key === 'disabled') {
      element.toggleAttribute('disabled', Boolean(value))
    } else if (key === 'selected' && element instanceof HTMLOptionElement) {
      element.selected = Boolean(value)
    } else if (key === 'hidden') {
      element.hidden = Boolean(value)
    } else {
      element.setAttribute(key, String(value))
    }
  }
  for (const [name, handler] of Object.entries(options.on ?? {})) {
    if (handler) element.addEventListener(name, handler as EventListener)
  }
  if (options.html != null) element.innerHTML = options.html
  append(element, children)
  return element
}

/**
 * Remplace le contenu d'une cible. Un second montage de la même vue sur la même cible est
 * ignoré : sans ce garde-fou, le `draw()` final du constructeur recevait les enfants dans
 * des variables encore non initialisées et un journal vide écrasait le journal rempli.
 */
export function mount(target: Element, ...children: Child[]) {
  const current = target as Element & { __mounted?: Node }
  const replacement = children.find((child): child is Node => child instanceof Node)
  if (current.__mounted && current.__mounted === replacement && replacement.isConnected && target.contains(replacement)) return
  const fragment = document.createDocumentFragment()
  append(fragment, children)
  target.replaceChildren(fragment)
  current.__mounted = replacement
}

export type IconNode = (typeof L)['Activity']

const SVG = 'http://www.w3.org/2000/svg'

/** Icônes employées par l'interface : nom court → nœud Lucide. */
export const icons = {
  activity: L.Activity,
  chevron: L.ChevronRight,
  copy: L.Copy,
  folder: L.FolderOpen,
  pause: L.Pause,
  play: L.Play,
  power: L.Power,
  replay: L.RefreshCw,
  search: L.Search,
  send: L.Send,
  shield: L.ShieldCheck,
  trash: L.Trash2,
  settings: L.Settings,
  columns: L.Columns2,
  rows: L.Rows2,
  x: L.X,
} satisfies Record<string, IconNode>

/** Rend une icône Lucide en `<svg>` 24 × 24, trait 1.5 arrondi, couleur du texte. */
export function icon(node: IconNode, size = 14): SVGSVGElement {
  const element = document.createElementNS(SVG, 'svg')
  element.setAttribute('viewBox', '0 0 24 24')
  element.setAttribute('width', String(size))
  element.setAttribute('height', String(size))
  element.setAttribute('fill', 'none')
  element.setAttribute('stroke', 'currentColor')
  element.setAttribute('stroke-width', '1.5')
  element.setAttribute('stroke-linecap', 'round')
  element.setAttribute('stroke-linejoin', 'round')
  element.setAttribute('aria-hidden', 'true')
  for (const [tag, attrs] of node) {
    const child = document.createElementNS(SVG, tag)
    for (const [key, value] of Object.entries(attrs)) child.setAttribute(key, String(value))
    element.append(child)
  }
  return element
}
