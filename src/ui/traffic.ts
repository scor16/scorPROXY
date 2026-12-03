/**
 * Journal de trafic : table plate à la Caido, plus récent en haut (ID décroissant).
 * Le filtre texte, la pause et le vidage restent dans la barre d'outils.
 */

import { api } from '../lib/api'
import { authority, formatBytes, formatMs, formatTime, statusFamily } from '../lib/format'
import {
  replaceFlows,
  selectFlow,
  setState,
  state,
  toast,
  visibleFlows,
} from '../state/store'
import type { FlowSummary } from '../types'
import { h, icons, mount, svg } from './dom'

let signature = ''
let body: HTMLElement | null = null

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
    const table = h(
      'table',
      { class: 'flow-table' },
      h(
        'thead',
        {},
        h(
          'tr',
          {},
          h('th', { class: 'col-id' }, 'ID'),
          h('th', { class: 'col-host' }, 'Host'),
          h('th', { class: 'col-method' }, 'Method'),
          h('th', { class: 'col-path' }, 'Path & Query'),
          h('th', { class: 'col-status' }, 'Status'),
          h('th', { class: 'col-size' }, 'Size'),
          h('th', { class: 'col-time' }, 'Response Time'),
          h('th', { class: 'col-sent' }, 'Request Sent At'),
        ),
      ),
    )
    const tbody = h('tbody')
    for (const flow of flows) tbody.append(renderFlow(flow))
    table.append(tbody)
    mount(body, table)
    body.querySelector<HTMLElement>('.flow-row.selected')?.scrollIntoView({ block: 'nearest' })
  }

  draw()
  // L'état change en dehors de ce composant (instantané IPC) : on redessine sur demande.
  target.addEventListener('scorproxy:refresh', () => {
    signature = ''
    draw()
  })
  return draw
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
    h(
      'div',
      { class: 'label' },
      state.flows.length
        ? 'ajustez le filtre'
        : 'configurez le proxy sur 127.0.0.1:8080 puis naviguez',
    ),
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
    h('div', { class: 'traffic-search' }, svg(icons.search), search),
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
                button.replaceChildren(svg(icons.play), 'Reprendre')
                return
              }
              setState('live', true)
              button.replaceChildren(svg(icons.pause), 'Pause')
              try {
                replaceFlows(await api.flows())
              } catch (error) {
                toast(String(error), 'error')
              }
            },
          },
        },
        svg(icons.pause),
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
        svg(icons.trash),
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
    h('td', { class: 'col-id num' }, String(flow.id)),
    h('td', { class: 'col-host truncate' }, authority(flow)),
    h('td', { class: 'col-method' }, h('span', { class: `method ${flow.method.toLowerCase()}` }, flow.method)),
    h('td', { class: 'col-path truncate' }, flow.target || '/'),
    h('td', { class: 'col-status' }, pill(flow.status)),
    h('td', { class: 'col-size num' }, formatBytes(flow.responseSize)),
    h('td', { class: 'col-time num' }, formatMs(flow.durationMs)),
    h('td', { class: 'col-sent num' }, formatTime(flow.timestamp)),
  )
}
