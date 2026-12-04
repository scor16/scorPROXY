/**
 * Contrats échangés entre le backend Rust et l'interface.
 *
 * Les corps circulent en base64 : un replay renvoie exactement les octets observés, y
 * compris binaires. `size` donne la taille réelle ; `kind` guide l'affichage.
 */

export type HeaderEntry = [string, string]

export type BodyKind = 'none' | 'text' | 'json' | 'form' | 'xml' | 'html' | 'javascript' | 'image' | 'binary'

export interface Message {
  headers: HeaderEntry[]
  /** Corps brut, base64. */
  body: string
  size: number
  kind: BodyKind
  durationMs?: number
  error?: string
}

export interface ResponseMessage extends Message {
  status: number
  reason: string
  httpVersion: string
}

/** Ligne compacte du journal de trafic. */
export interface FlowSummary {
  id: number
  seq: number
  timestamp: number
  method: string
  scheme: string
  host: string
  port: number
  target: string
  status: number | null
  statusText: string
  durationMs: number | null
  requestSize: number
  responseSize: number
  client: string
}

export interface Flow extends FlowSummary {
  requestStart: string
  responseStart: string
  request: Message
  response: ResponseMessage | null
  issues: string[]
}

export interface ReplayRequest {
  method: string
  url: string
  headers: HeaderEntry[]
  /** Corps brut, base64. */
  body: string
  insecureTls: boolean
}

export interface ReplayResponse {
  status: number
  reason: string
  httpVersion: string
  headers: HeaderEntry[]
  body: string
  size: number
  kind: BodyKind
  durationMs: number
  url: string
  /** Ligne de départ telle que reçue (`HTTP/1.1 200 OK`). */
  statusLine: string
  issues: string[]
}

export type ServerEvent =
  | { type: 'flow-started'; flow: FlowSummary }
  | { type: 'flow-completed'; flow: FlowSummary }
  | { type: 'flow-failed'; flow: FlowSummary }
  | { type: 'flow-deleted'; id: number }
  | { type: 'flows-cleared' }
