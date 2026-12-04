/**
 * Journal de trafic : table plate à la Caido, plus récent en haut (ID décroissant).
 * Colonnes redimensionnables (une colonne élastique absorbe le reste), largeurs mémorisées.
 * Le filtre texte, la pause et le vidage restent dans la barre d'outils.
 */

import { api } from '../lib/api'
import { authority, formatBytes, formatMs, formatTime, statusFamily } from '../lib/format'
import { replaceFlows, selectFlow, setState, state, toast, visibleFlows } from '../state/store'
import type { FlowSummary } from '../types'
import { h, icon, icons, mount } from './dom'

interface Column {
  key: string
  label: string
  /** Largeur initiale en pixels ; `flex` pour la colonne qui absorbe le reste. */
  width: number
  flex?: boolean
  align?: 'right'
}

const COLUMNS: Column[] = [
  { key: 'id', label: 'ID', width: 56, align: 'right' },
  { key: 'client', label: 'Client', width: 150 },
  { key: 'host', label: 'Host', width: 200 },
  { key: 'method', label: 'Method', width: 76 },
  { key: 'path', label: 'Path & Query', width: 0, flex: true },
  { key: 'status', label: 'Status', width: 70, align: 'right' },
  { key: 'size', label: 'Size', width: 76, align: 'right' },
  { key: 'time', label: 'Response Time', width: 104, align: 'right' },
  { key: 'sent', label: 'Request Sent At', width: 108, align: 'right' },
]

const STORAGE = 'scorproxy.columns'

let signature = ''
let body: HTMLElement | null = null
let widths = loadWidths()

function loadWidths(): Record<string, number> {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE) ?? '{}') as Record<string, number>
    return Object.fromEntries(COLUMNS.map((column) => [column.key, Number(raw[column.key]) || column.width]))
  } catch {
    return Object.fromEntries(COLUMNS.map((column) => [column.key, column.width]))
  }
}

function saveWidths() {
  try {
    localStorage.setItem(STORAGE, JSON.stringify(widths))
  } catch {
    // Stockage absent : largeurs valables pour la session.
  }
}

export function renderTraffic(target: HTMLElement) {
  body = h('div', { class: 'traffic-body' })
  target.classList.add('traffic-pane')
  mount(target, toolbar(), body)

  const draw = () => {
    if (!body) return
    const flows = latestFirst()
    const next = `${state.selected}|${flows.length}|${flows.length ? flows[0].id : 0}|${flows
      .map((flow) => `${flow.id}:${flow.status}:${flow.responseSize}:${flow.durationMs}`)
      .join(',')}|${state.filter}`
    if (next === signature) return
    signature = next
    if (!flows.length) {
      mount(body, empty())
      return
    }
    const table = h('table', { class: 'flow-table' }, colgroup())
    const thead = h('thead')
    const headRow = h('tr')
    for (const column of COLUMNS) headRow.append(headCell(column))
    thead.append(headRow)
    const tbody = h('tbody')
    for (const flow of flows) tbody.append(renderFlow(flow))
    table.append(thead, tbody)
    mount(body, table)
    body.querySelector<HTMLElement>('.flow-row.selected')?.scrollIntoView({ block: 'nearest' })
  }

  draw()
  // L'état change en dehors de ce composant (événements de capture) : redessin sur demande.
  target.addEventListener('scorproxy:refresh', () => {
    signature = ''
    draw()
  })
  return draw
}

/** `<colgroup>` : une largeur pixel par colonne, une seule sans largeur (élastique). */
function colgroup(): HTMLElement {
  const group = h('colgroup')
  for (const column of COLUMNS) {
    const col = h('col', { attrs: { 'data-col': column.key } })
    if (column.flex) col.className = 'flex'
    else col.style.width = `${widths[column.key]}px`
    group.append(col)
  }
  return group
}

/** En-tête avec poignée de redimensionnement (souris, clavier, double-clic pour revenir). */
function headCell(column: Column): HTMLElement {
  const cell = h(
    'th',
    { class: `col-${column.key}${column.align ? ' right' : ''}`, attrs: { 'data-col': column.key, title: `${column.label} — glisser le bord pour élargir` } },
    h('span', { class: 'col-label truncate' }, column.label),
  )
  if (column.flex) return cell
  const grip = h('span', { class: 'col-grip', attrs: { role: 'separator', 'aria-orientation': 'vertical', tabindex: '0' } })
  const apply = (value: number) => {
    widths[column.key] = Math.max(44, Math.min(1200, Math.round(value)))
    const col = body?.querySelector<HTMLTableColElement>(`col[data-col="${column.key}"]`)
    if (col) col.style.width = `${widths[column.key]}px`
  }
  grip.addEventListener('pointerdown', (event) => {
    event.preventDefault()
    event.stopPropagation()
    grip.setPointerCapture(event.pointerId)
    const startX = event.clientX
    const startWidth = cell.getBoundingClientRect().width
    const move = (move: PointerEvent) => apply(startWidth + move.clientX - startX)
    const up = () => {
      grip.removeEventListener('pointermove', move)
      grip.removeEventListener('pointerup', up)
      grip.removeEventListener('pointercancel', up)
      saveWidths()
    }
    grip.addEventListener('pointermove', move)
    grip.addEventListener('pointerup', up)
    grip.addEventListener('pointercancel', up)
  })
  grip.addEventListener('keydown', (event) => {
    const step = event.shiftKey ? 40 : 12
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      event.preventDefault()
      apply(widths[column.key] + (event.key === 'ArrowLeft' ? -step : step))
      saveWidths()
    }
  })
  grip.addEventListener('dblclick', (event) => {
    event.stopPropagation()
    apply(column.width)
    saveWidths()
  })
  cell.append(grip)
  return cell
}

/** `state.flows` est trié par `seq` croissant ; l'ID suit le même ordre. */
function latestFirst(): FlowSummary[] {
  return visibleFlows().slice().reverse()
}

function empty(): HTMLElement {
  return h(
    'div',
    { class: 'empty' },
    h('div', { class: 'big' }, state.flows.length ? 'Aucun résultat' : 'Aucun trafic'),
    h('div', { class: 'label' }, state.flows.length ? 'ajustez le filtre' : 'configurez le proxy sur 127.0.0.1:8080 puis naviguez'),
  )
}

function toolbar(): HTMLElement {
  const search = h('input', {
    class: 'input traffic-filter',
    attrs: { type: 'search', placeholder: 'Filtrer — méthode, hôte, chemin, statut', spellcheck: 'false', value: state.filter },
    on: {
      input: (event) => {
        signature = ''
        setState('filter', (event.target as HTMLInputElement).value)
      },
    },
  })
  return h(
    'div',
    { class: 'traffic-toolbar' },
    h('div', { class: 'traffic-search' }, icon(icons.search), search),
    h(
      'div',
      { class: 'traffic-actions' },
      h(
        'button',
        {
          class: 'btn ghost sm',
          attrs: { title: 'Suspendre / reprendre la diffusion' },
          on: {
            click: async (event) => {
              const button = event.currentTarget as HTMLButtonElement
              if (state.live) {
                setState('live', false)
                button.replaceChildren(icon(icons.play), 'Reprendre')
                return
              }
              setState('live', true)
              button.replaceChildren(icon(icons.pause), 'Pause')
              try {
                replaceFlows(await api.flows())
              } catch (error) {
                toast(String(error), 'error')
              }
            },
          },
        },
        icon(icons.pause),
        'Pause',
      ),
      h(
        'button',
        {
          class: 'btn ghost sm',
          attrs: { title: 'Vider le journal (et les flux du serveur)' },
          on: {
            click: async () => {
              if (!state.flows.length) return
              try {
                await api.clearFlows()
              } catch (error) {
                toast(String(error), 'error')
              }
              replaceFlows([])
              selectFlow(null)
              signature = ''
            },
          },
        },
        icon(icons.trash),
        'Vider',
      ),
    ),
  )
}

function pill(status: number | null): HTMLElement {
  if (status == null) return h('span', { class: 'pill pulse' }, '···')
  return h('span', { class: `pill s${statusFamily(status)}` }, String(status))
}

function renderFlow(flow: FlowSummary): HTMLElement {
  return h(
    'tr',
    {
      class: `flow-row${state.selected === flow.id ? ' selected' : ''}${flow.status == null ? ' pending' : ''}`,
      attrs: { title: `${flow.method} ${flow.scheme}://${authority(flow)}${flow.target}\n${flow.status ?? ''} ${flow.statusText}`, tabindex: '0' },
      on: {
        click: () => selectFlow(flow.id),
        // Clic droit : supprime le flux (journal local).
        contextmenu: async (event) => {
          event.preventDefault()
          try {
            await api.deleteFlow(flow.id)
          } catch (error) {
            toast(String(error), 'error')
          }
        },
      },
    },
    h('td', { class: 'col-id' }, String(flow.id)),
    h('td', { class: 'col-client truncate' }, flow.client),
    h('td', { class: 'col-host truncate' }, authority(flow)),
    h('td', { class: 'col-method' }, h('span', { class: `method ${flow.method.toLowerCase()}` }, flow.method)),
    h('td', { class: 'col-path truncate' }, flow.target || '/'),
    h('td', { class: 'col-status' }, pill(flow.status)),
    h('td', { class: 'col-size' }, formatBytes(flow.responseSize)),
    h('td', { class: 'col-time' }, formatMs(flow.durationMs)),
    h('td', { class: 'col-sent' }, formatTime(flow.timestamp)),
  )
}
