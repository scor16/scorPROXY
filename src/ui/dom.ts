/**
 * Fabriques DOM. `h(tag, options, ...enfants)` crée un élément ; le texte est échappé par
 * construction (seul `html` permet du balisage, réservé aux snippets internes).
 */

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

/** Remplace le contenu d'une cible par les nœuds donnés. */
export function mount(target: Element, ...children: Child[]) {
  const fragment = document.createDocumentFragment()
  append(fragment, children)
  target.replaceChildren(fragment)
}

export function svg(paths: string, size = 14): SVGSVGElement {
  const element = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  element.setAttribute('viewBox', '0 0 24 24')
  element.setAttribute('width', String(size))
  element.setAttribute('height', String(size))
  element.setAttribute('fill', 'none')
  element.setAttribute('stroke', 'currentColor')
  element.setAttribute('stroke-width', '1.5')
  element.setAttribute('stroke-linecap', 'square')
  element.setAttribute('stroke-linejoin', 'miter')
  element.setAttribute('aria-hidden', 'true')
  element.innerHTML = paths
  return element
}

/** Icônes tracées à la plume (traits 1.5, angles carrés). */
export const icons = {
  pause: 'M8 4v16M16 4v16',
  play: 'M7 4l13 8-13 8V4z',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
  replay: 'M4 12a8 8 0 1 0 3-6.2M4 4v5h5',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM16 16l4 4',
  send: 'M4 12h15M13 6l6 6-6 6',
  copy: 'M9 9h10v11H9zM5 15V4h10',
  chevron: 'M9 6l6 6-6 6',
  shield: 'M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6l8-3z',
  folder: 'M3 6h6l2 3h10v10H3z',
  power: 'M12 3v8M6 7a8 8 0 1 0 12 0',
  activity: 'M3 12h4l3-7 4 14 3-7h4',
} as const
