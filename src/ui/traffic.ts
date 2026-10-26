/**
 * Journal de trafic : arbre hôte → requêtes à la manière d'un inspecteur réseau.
 * Le niveau hôte agrège le nombre d'échanges, le volume et la latence maximale.
 */

import { api } from '../lib/api'
import { authority, displayUrl, formatBytes, formatMs, formatTime, statusFamily } from '../lib/format'
import {
  replaceFlows,
  selectFlow,
  setState,
  state,
  subscribe,
  toast,
  visibleFlows,
} from '../state/store'
import type { FlowSummary } from '../types'
import { h, icons, mount, svg } from './dom'

interface HostGroup {
  key: string
  flows: FlowSummary[]
  bytes: number
  maxMs: number
}

/** Hôtes repliés par l'utilisateur (clé `schéma://hôte:port`). */
const collapsed = new Set<string>()
let signature = ''

export function renderTraffic(root: HTMLElement) {
  root.classList.add('traffic-pane')
  const body = h('div', { class: 'traffic-body' })
  mount(root, toolbar(), body)

  const draw = () => {
    const flows = visibleFlows()
    const next = `${state.selected}|${flows.length}|${flows.length ? flows[flows.length - 1].id : 0}|${flows
      .map((flow) => `${flow.id}:${flow.status}`)
      .join(',')}|${state.filter}`
    if (next === signature) return
    signature = next
    if (!flows.length) {
      mount(body, empty())
      return
    }
    const groups = new Map<string, HostGroup>()
    for (const flow of flows) {
      const key = `${flow.scheme}://${authority(flow)}`
      let group = groups.get(key)
      if (!group) {
        group = { key, flows: [], bytes: 0, maxMs: 0 }
        groups.set(key, group)
      }
      group.flows.push(flow)
      group.bytes += flow.responseSize
      group.maxMs = Math.max(group.maxMs, flow.durationMs ?? 0)
    }
    const fragment = document.createDocumentFragment()
    for (const group of groups.values()) fragment.append(renderHost(group))
    body.replaceChildren(fragment)
    body.querySelector<HTMLElement>('.flow-row.selected')?.scrollIntoView({ block: 'nearest' })
  }

  draw()
  // L'état change en dehors de ce composant (instantané IPC) : on redessine sur demande.
  root.addEventListener('scorproxy:refresh', () => {
    signature = ''
    draw()
  })
  return draw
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

function renderHost(group: HostGroup): HTMLElement {
  const open = !collapsed.has(group.key)
  const list = h('div', { class: 'host-requests' })
  list.hidden = !open
  for (const flow of group.flows) list.append(renderFlow(flow))

  const toggle = h(
    'button',
    {
      class: `host-row${open ? ' open' : ''}`,
      attrs: { 'aria-expanded': open },
      on: {
        click: (event) => {
          if (collapsed.has(group.key)) collapsed.delete(group.key)
          else collapsed.add(group.key)
          const isOpen = !collapsed.has(group.key)
          toggle.classList.toggle('open', isOpen)
          toggle.setAttribute('aria-expanded', String(isOpen))
          list.hidden = !isOpen
          event.stopPropagation()
        },
      },
    },
    h('span', { class: 'chevron' }, svg(icons.chevron, 12)),
    h('span', { class: 'host-name truncate' }, group.key),
    h('span', { class: 'host-metrics' }, `${group.flows.length} REQ · ${formatBytes(group.bytes)} · ${formatMs(group.maxMs)}`),
  )
  return h('div', { class: 'host-group' }, toggle, list)
}

function pill(status: number | null): HTMLElement {
  if (status == null) return h('span', { class: 'pill pulse' }, '···')
  return h('span', { class: `pill s${statusFamily(status)}` }, String(status))
}

function renderFlow(flow: FlowSummary): HTMLElement {
  const row = h(
    'button',
    {
      class: `flow-row${state.selected === flow.id ? ' selected' : ''}${flow.status == null ? ' pending' : ''}`,
      attrs: { title: `${flow.method} ${displayUrl(flow)}\n${flow.status ?? ''} ${flow.statusText}` },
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
    h('span', { class: `method ${flow.method.toLowerCase()}` }, flow.method),
    pill(flow.status),
    h('span', { class: 'flow-path truncate' }, flow.target || '/'),
    h('span', { class: 'diag-label' }, formatTime(flow.timestamp)),
    h('span', { class: 'diag-label' }, formatBytes(flow.responseSize)),
    h('span', { class: 'diag-label' }, formatMs(flow.durationMs)),
  )
  return row
}

/** Réabonnement unique aux changements d'état (appelé une fois par main). */
export function bindTraffic(draw: () => void) {
  return subscribe((_, changed) => {
    if (changed.has('flows') || changed.has('filter') || changed.has('selected')) draw()
  })
}
