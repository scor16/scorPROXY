/** Formats d'affichage partagés (temps, tailles, latences, URLs). */

import type { FlowSummary } from '../types'

export function formatTime(timestamp: number): string {
  const date = new Date(timestamp)
  const pad = (value: number, width = 2) => String(value).padStart(width, '0')
  return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}.${pad(date.getMilliseconds(), 3).slice(0, 2)}`
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`
}

export function formatMs(ms: number | null | undefined): string {
  if (ms == null) return '—'
  return ms < 10 ? `${ms.toFixed(1)} ms` : `${Math.round(ms)} ms`
}

/** `host:port` sans le port par défaut du schéma. */
export function authority(flow: Pick<FlowSummary, 'scheme' | 'host' | 'port'>): string {
  const defaultPort = flow.scheme === 'https' ? 443 : 80
  return flow.port === defaultPort ? flow.host : `${flow.host}:${flow.port}`
}

export function displayUrl(flow: FlowSummary): string {
  return `${flow.scheme}://${authority(flow)}${flow.target}`
}

/** Code couleur des statuts HTTP (famille 1xx…5xx). */
export function statusFamily(status: number | null): number {
  return status == null ? 0 : Math.min(5, Math.floor(status / 100))
}
