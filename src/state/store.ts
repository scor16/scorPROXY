/**
 * État de l'interface : store observable minimal, sans framework.
 *
 * `flows` est tenu trié par `seq` (ordre du journal). `flowsIndex` donne la position de
 * chaque flux pour mettre à jour une ligne sans parcourir la liste.
 */

import type { FlowSummary, ServerEvent } from '../types'

export type Connection = 'connecting' | 'connected' | 'offline'

export interface Toast {
  text: string
  tone: 'info' | 'error'
  /** Détail technique (statut HTTP, cause) affiché sous le message principal. */
  detail?: string
}

export interface AppState {
  connection: Connection
  flows: FlowSummary[]
  flowsIndex: Map<number, number>
  selected: number | null
  live: boolean
  filter: string
  toast: Toast | null
}

const listeners = new Set<(state: AppState, changed: Set<keyof AppState>) => void>()

export const state: AppState = {
  connection: 'connecting',
  flows: [],
  flowsIndex: new Map(),
  selected: null,
  live: true,
  filter: '',
  toast: null,
}

export function subscribe(listener: (state: AppState, changed: Set<keyof AppState>) => void): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

function emit(changed: Array<keyof AppState>) {
  const set = new Set(changed)
  for (const listener of listeners) listener(state, set)
}

export function setState<Key extends keyof AppState>(key: Key, value: AppState[Key]) {
  if (state[key] === value) return
  state[key] = value
  emit([key])
}

let toastTimer: number | undefined

export function toast(text: string, tone: 'info' | 'error' = 'info', detail?: string) {
  window.clearTimeout(toastTimer)
  setState('toast', { text, tone, detail })
  toastTimer = window.setTimeout(() => setState('toast', null), tone === 'error' ? 9000 : 3500)
}

/** Ferme la notification en cours (bouton de l'alerte). */
export function dismissToast() {
  window.clearTimeout(toastTimer)
  setState('toast', null)
}

function insertionPoint(flows: FlowSummary[], seq: number): number {
  let lo = 0
  let hi = flows.length
  while (lo < hi) {
    const mid = (lo + hi) >> 1
    if (flows[mid].seq < seq) lo = mid + 1
    else hi = mid
  }
  return lo
}

/**
 * Diagnostic (console et Réglages) : toute mutation du journal qui *réduit* la liste est
 * tracée avec sa pile d'appel. Installé une fois.
 */
export const trail: string[] = []
function trace(what: string, before: number, after: number) {
  const line = `${new Date().toISOString().slice(11, 23)} ${what} : ${before} → ${after} flux`
  trail.push(line)
  if (trail.length > 200) trail.shift()
  if (after < before) console.debug(`[store] ${line}`, new Error().stack)
}

/** Reconstruit l'index à partir d'une position (coût O(n − at)). */
function reindexFrom(at: number) {
  for (let i = Math.max(0, at); i < state.flows.length; i++) state.flowsIndex.set(state.flows[i].id, i)
}

export function upsertFlow(flow: FlowSummary) {
  const index = state.flowsIndex.get(flow.id)
  if (index != null) {
    state.flows[index] = flow
  } else {
    const at = insertionPoint(state.flows, flow.seq)
    state.flows.splice(at, 0, flow)
    reindexFrom(at)
  }
  emit(['flows'])
}

export function replaceFlows(flows: FlowSummary[]) {
  trace('replaceFlows', state.flows.length, flows.length)
  state.flows = [...flows].sort((a, b) => a.seq - b.seq)
  state.flowsIndex.clear()
  reindexFrom(0)
  emit(['flows'])
}

export function removeFlow(id: number) {
  trace(`removeFlow ${id}`, state.flows.length, state.flows.length - 1)
  state.flows = state.flows.filter((flow) => flow.id !== id)
  state.flowsIndex.clear()
  reindexFrom(0)
  if (state.selected === id) state.selected = null
  emit(['flows', ...(state.selected === id || state.selected == null ? (['selected'] as const) : [])])
}

export function selectFlow(id: number | null) {
  // Une sélection orpheline (flux supprimé, vidage, rechargement) est ignorée : l'inspecteur
  // ne passe jamais en chargement puis en erreur pour un flux absent.
  if (id != null && !state.flowsIndex.has(id)) return
  setState('selected', id)
}

export function applyEvent(event: ServerEvent) {
  switch (event.type) {
    case 'flow-started':
      // Une requête en vol s'affiche « en attente » ; si la diffusion est suspendue
      // (`live` = false), elle n'apparaît qu'au dégel via l'instantané.
      if (state.live) upsertFlow(event.flow)
      break
    case 'flow-completed':
    case 'flow-failed':
      if (state.live) upsertFlow(event.flow)
      break
    case 'flow-deleted':
      removeFlow(event.id)
      break
    case 'flows-cleared':
      trace(`événement flows-cleared`, state.flows.length, 0)
      state.flows = []
      state.flowsIndex.clear()
      state.selected = null
      emit(['flows', 'selected'])
      break
  }
}



/** Filtre texte simple : plusieurs mots = ET logique sur méthode + URL + statut. */
export function visibleFlows(): FlowSummary[] {
  const needle = state.filter.trim().toLowerCase()
  if (!needle) return state.flows
  const parts = needle.split(/\s+/).filter(Boolean)
  return state.flows.filter((flow) => {
    const haystack =
      `${flow.method} ${flow.scheme}://${flow.host}:${flow.port}${flow.target} ${flow.status ?? ''} ${flow.statusText}`.toLowerCase()
    return parts.every((part) => haystack.includes(part))
  })
}

export function selectedFlow(): FlowSummary | undefined {
  if (state.selected == null) return undefined
  const index = state.flowsIndex.get(state.selected)
  return index == null ? undefined : state.flows[index]
}
