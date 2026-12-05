/**
 * Inspecteur : requête et réponse côte à côte, à la manière de Caido. Le rendu vient du
 * composant partagé `message.ts` : Pretty montre le message brut coloré (format Curl),
 * Too pretty aligne les entêtes et reformate les corps, Raw reste sans couleur. Les deux
 * volets sont séparés par une poignée réglable.
 */

import { api } from '../lib/api'
import { b64decode, isTextual, toText } from '../lib/bytes'
import { authority, displayUrl, formatBytes, formatMs } from '../lib/format'
import { selectedFlow, state, subscribe, toast } from '../state/store'
import type { Flow, Message } from '../types'
import { h, icon, icons, mount } from './dom'
import { MODES, MessageView, type MessageParts, type Mode } from './message'
import { splitter } from './split'

let cache: { id: number; flow: Flow } | null = null
let requestMode: Mode = 'pretty'
let responseMode: Mode = 'pretty'
let root: HTMLElement | null = null
let onReplay: ((flow: Flow) => void) | null = null
/** Abonnement du dernier montage : un nouveau montage remplace le précédent. */
let unsubscribe: (() => void) | null = null
/** Demande en cours : une réponse plus ancienne arrivée tard ne l'écrase pas. */
let wanted: number | null = null

export function renderDetail(target: HTMLElement, replay: (flow: Flow) => void) {
  if (root === target && onReplay) return
  unsubscribe?.()
  root = target
  onReplay = replay
  target.classList.add('detail-pane')
  unsubscribe = subscribe((_, changed) => {
    if (!changed.has('selected')) return
    if (state.selected === wanted && cache?.id === state.selected) return
    wanted = state.selected
    cache = null
    requestMode = 'pretty'
    responseMode = 'pretty'
    void draw()
  })
  void draw()
}

async function draw() {
  if (!root) return
  const ref = selectedFlow()
  if (!ref) {
    mount(
      root,
      h('div', { class: 'empty' }, h('div', { class: 'big' }, 'Sélectionnez une requête'), h('div', { class: 'label' }, 'requête et réponse côte à côte')),
    )
    return
  }
  wanted = state.selected
  if (cache?.id !== ref.id) {
    mount(root, h('div', { class: 'detail-loading label' }, 'CHARGEMENT…'))
    try {
      const flow = await api.flow(ref.id)
      if (state.selected !== ref.id) return
      cache = { id: ref.id, flow }
    } catch (error) {
      mount(root, h('div', { class: 'empty' }, h('div', { class: 'big' }, 'Détail indisponible'), h('div', { class: 'label' }, String(error))))
      return
    }
  }
  const flow = cache.flow
  const response = flow.response
  const requestParts = flow.request ? partsOf(flow.request, flow.requestStart, flow.method) : null
  const responseParts = response ? partsOf(response, flow.responseStart, '') : null

  const head = h(
    'div',
    { class: 'inspect-head' },
    h('span', { class: 'label-sm' }, `#${flow.id}`),
    h('span', { class: `method ${flow.method.toLowerCase()}` }, flow.method),
    h('span', { class: 'label-sm' }, response ? String(response.status) : '···'),
    // L'URL affichée s'arrête au domaine : la cible exacte est lue sur la ligne de départ.
    h('span', { class: 'inspect-url mono truncate', attrs: { title: `origine ${origin(flow)}, cible ${flow.target || '/'}` } }, origin(flow)),
    h('span', { class: 'flex-1' }),
    h('span', { class: 'label-sm dim' }, `${formatBytes(flow.responseSize)} · ${formatMs(flow.durationMs)}`),
    h('button', { class: 'btn ghost sm', attrs: { title: 'Copier en curl' }, on: { click: () => void copy(toCurl(flow)) } }, icon(icons.copy), 'Curl'),
    h(
      'button',
      { class: 'btn sm solid', attrs: { title: 'Ouvrir dans le Replay (Ctrl+R)' }, on: { click: () => onReplay?.(flow) } },
      icon(icons.replay),
      'Replay',
    ),
  )

  const compare = splitter({ at: 'detail', axis: 'x', className: 'compare' })
  compare.paint(
    pane('Request', requestParts ? `${requestParts.headers.length} entêtes · ${formatBytes(flow.request.size)}` : 'indisponible', requestParts, requestMode, (mode) => {
      requestMode = mode
      void draw()
    }),
    pane('Response', response ? `${response.status} · ${formatBytes(response.size)}` : 'en attente', responseParts, responseMode, (mode) => {
      responseMode = mode
      void draw()
    }),
  )

  const issues = flow.issues.length
    ? h('div', { class: 'issues' }, ...flow.issues.map((issue) => h('div', { class: 'label-sm issue' }, issue)))
    : null

  mount(root, head, compare, issues)
}

/** Origine seule (`https://hôte:port`) : le chemin est porté par la ligne de départ. */
function origin(flow: Flow): string {
  return `${flow.scheme}://${authority(flow)}`
}

/** Message stocké → parties affichables (corps textuel ou aperçu hexadécimal). */
function partsOf(message: Message, start: string, method: string): MessageParts {
  const bytes = b64decode(message.body)
  const textual = isTextual(bytes)
  const line = start || `${method} /`
  return {
    start: line,
    headers: message.headers,
    body: textual ? toText(bytes) : hexPreview(bytes),
    kind: message.kind,
    binary: !textual,
  }
}

function pane(title: string, meta: string, parts: MessageParts | null, mode: Mode, onMode: (mode: Mode) => void): HTMLElement {
  const modes = h('div', { class: 'segmented' })
  for (const item of MODES) {
    modes.append(
      h(
        'button',
        { class: `seg${mode === item.value ? ' on' : ''}`, attrs: { disabled: !parts, title: item.title }, on: { click: () => onMode(item.value) } },
        item.label,
      ),
    )
  }
  return h(
    'section',
    { class: 'compare-pane' },
    h(
      'div',
      { class: 'compare-head' },
      h('span', { class: 'compare-title' }, title),
      h('span', { class: 'label-sm' }, meta),
      h('span', { class: 'flex-1' }),
      modes,
    ),
    h(
      'div',
      { class: 'compare-body' },
      parts ? MessageView(parts, mode) : h('div', { class: 'empty small' }, h('div', { class: 'label' }, 'réponse en attente')),
    ),
  )
}

/** Corps binaire : aperçu hexadécimal (16 octets par ligne, décalage inclus). */
function hexPreview(bytes: Uint8Array): string {
  const lines: string[] = []
  for (let offset = 0; offset < Math.min(bytes.length, 4096); offset += 16) {
    const slice = bytes.subarray(offset, offset + 16)
    const hex = Array.from(slice, (b) => b.toString(16).padStart(2, '0')).join(' ')
    const ascii = Array.from(slice, (b) => (b >= 0x20 && b < 0x7f ? String.fromCharCode(b) : '.')).join('')
    lines.push(`${offset.toString(16).padStart(6, '0')}  ${hex.padEnd(47)}  ${ascii}`)
  }
  return lines.join('\n')
}

/** Équivalent curl de la requête. */
export function toCurl(flow: Flow): string {
  const lines = [`curl -X ${flow.method} '${displayUrl(flow)}'`]
  for (const [name, value] of flow.request.headers) {
    if (name.toLowerCase() === 'content-length') continue
    lines.push(`  -H '${name.replace(/'/g, `'\\''`)}: ${value.replace(/'/g, `'\\''`)}'`)
  }
  const bytes = b64decode(flow.request.body)
  if (bytes.length && isTextual(bytes)) {
    const body = toText(bytes)
    lines.push(`  --data-raw '${body.replace(/'/g, `'\\''`)}'`)
  }
  return lines.join(' \\\n')
}

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text)
    toast('Copié dans le presse-papiers')
  } catch (error) {
    toast(`Copie impossible : ${error}`, 'error')
  }
}
