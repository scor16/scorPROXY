/**
 * Client de l'API locale de scorPROXY et du flux d'événements.
 *
 * Toutes les routes sont relatives : l'interface est servie par le même serveur que l'API.
 */

import type { Flow, FlowSummary, ReplayRequest, ReplayResponse, ServerEvent } from '../types'
import { isDesktop, lanCall } from './desktop'

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message)
    this.name = 'ApiError'
  }
}

async function call<T>(path: string, init?: RequestInit): Promise<T> {
  const headers = new Headers(init?.headers)
  if (init?.body && !headers.has('content-type')) headers.set('content-type', 'application/json')
  const response = await fetch(path, { ...init, headers })
  if (!response.ok) {
    throw new ApiError((await response.text().catch(() => '')) || response.statusText, response.status)
  }
  if (response.status === 204) return undefined as T
  return (await response.json()) as T
}

/**
 * Transport : IPC Tauri (fonctionne depuis `tauri://localhost`) quand l'application de
 * bureau est présente, sinon HTTP direct (navigateur de développement, même origine).
 */
async function transport<T>(path: string, method: 'GET' | 'DELETE' | 'POST' = 'GET', body?: unknown): Promise<T> {
  if (isDesktop()) return lanCall<T>(path, method, body)
  const response = await call<Response>(path, {
    method,
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  return (await response.json()) as T
}

export const api = {
  flows: () => transport<FlowSummary[]>('/api/flows'),
  flow: (id: number) => transport<Flow>(`/api/flows/${id}`),
  deleteFlow: (id: number) => transport<void>(`/api/flows/${id}`, 'DELETE').then(() => undefined),
  clearFlows: () => transport<void>('/api/flows', 'DELETE').then(() => undefined),
  replayDraft: (id: number) => transport<ReplayRequest>(`/api/replay/from/${id}`),
  replay: (request: ReplayRequest) => transport<ReplayResponse>('/api/replay', 'POST', request),
}

/**
 * Flux d'événements par long-polling (`/api/events`). Le WebSocket n'est pas retenu : sur
 * l'origine locale de Tauri (`tauri://localhost`), `new WebSocket()` lève une SecurityError.
 * Chaque réponse porte `{ last, events }` ; on redemande à partir du dernier numéro reçu.
 */
/** Journal des derniers essais (affiché par Réglages → Diagnostic). */
export const diagnostics: string[] = []

/** Sonde unique : pourquoi une requête `fetch` échoue-t-elle depuis la page ? */
let diagnosis: string | null = null
async function diagnoseFetchFailure(): Promise<string> {
  if (diagnosis) return diagnosis
  try {
    const response = await fetch('http://127.0.0.1:1/api/health', { mode: 'cors' })
    diagnosis = `sonde ${response.status}`
  } catch (error) {
    const text = error instanceof Error ? `${error.name}: ${error.message}` : String(error)
    diagnosis = text.includes('Load failed') ? 'connexion bloquée (CORS/privé)' : text.slice(0, 50)
  }
  // Second essai : même origine (doit réussir si l'API répond depuis cette origine).
  try {
    const response = await fetch('/api/health', { cache: 'no-store' })
    diagnosis += ` · locale ${response.status}`
  } catch (error) {
    diagnosis += ` · locale ${error instanceof Error ? error.name : 'ERR'}`
  }
  return diagnosis
}

export function connectEvents(
  onEvent: (event: ServerEvent) => void,
  onStatus: (state: 'connecting' | 'connected' | 'offline', detail?: string) => void,
): () => void {
  let stopped = false
  let after = 0
  let lastStart = performance.now()
  let failures = 0

  const loop = async () => {
    onStatus('connecting')
    while (!stopped) {
      try {
        lastStart = performance.now()
        const started = lastStart
        if (isDesktop()) {
          const payload = await lanCall<{ last: number; events: Array<ServerEvent & { seq: number }> }>(
            `/api/events?after=${after}`,
          )
          failures = 0
          onStatus('connected')
          dispatch(payload.events)
          after = payload.last
          diagnostics.push(`ipc ok · ${payload.events.length} événement(s)`)
          continue
        }
        const response = await fetch(`/api/events?after=${after}`, { cache: 'no-store' })
        const elapsed = Math.round(performance.now() - started)
        if (!response.ok) throw new Error(`HTTP ${response.status}`)
        if (response.type === 'opaque') throw new Error('réponse opaque (CORS)')
        diagnostics.push(`poll ok ${response.status} en ${elapsed} ms`)
        const payload = (await response.json()) as { last: number; events: Array<ServerEvent & { seq: number }> }
        failures = 0
        onStatus('connected')
        for (const event of payload.events) {
          if (event.type === 'flow-started' || event.type === 'flow-completed' || event.type === 'flow-failed') {
            onEvent({ type: event.type, flow: event.flow })
          } else if (event.type === 'flow-deleted') {
            onEvent({ type: 'flow-deleted', id: event.id })
          } else if (event.type === 'flows-cleared') {
            onEvent({ type: 'flows-cleared' })
          }
        }
        after = payload.last
      } catch (error) {
        failures += 1
        // Cause lisible : `TypeError: Load failed` ne dit pas si c'est l'origine, la
        // politique ou le réseau ; une sonde sépare les cas.
        diagnostics.push(`poll échec après ${Math.round(performance.now() - lastStart)} ms`)
        // Pas de sonde réseau externe : deux `fetch` vers 127.0.0.1:1 et l'origine cassent
        // l'interface servie par l'API de l'app (requêtes refusées par le garde CORS).
        const hint = isDesktop() ? 'transport IPC' : await diagnoseFetchFailure()
        const reason = error instanceof Error ? error.message : String(error)
        onStatus('offline', `${reason} (${hint})`.slice(0, 90))
        await new Promise((resolve) => setTimeout(resolve, Math.min(5000, 300 * 2 ** failures)))
      }
    }
  }

  /** Transmet les événements reçus au store (le format diffère de `ServerEvent` par `seq`). */
  const dispatch = (events: Array<ServerEvent & { seq?: number }>) => {
    for (const event of events) {
      if (event.type === 'flow-started' || event.type === 'flow-completed' || event.type === 'flow-failed') {
        onEvent({ type: event.type, flow: event.flow })
      } else if (event.type === 'flow-deleted') {
        onEvent({ type: 'flow-deleted', id: event.id })
      } else if (event.type === 'flows-cleared') {
        onEvent({ type: 'flows-cleared' })
      }
    }
  }

  void loop()
  return () => {
    stopped = true
  }
}

