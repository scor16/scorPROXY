#!/usr/bin/env node
/**
 * Vérification complète de l'application : tests Rust (cœur + shell), typage et build de
 * l'interface. Sort en erreur au premier échec.
 */
import { spawnSync } from 'node:child_process'

const steps = [
  ['tests du cœur', 'cargo', ['test', '--manifest-path', 'scorproxy-core/Cargo.toml']],
  ['typage de l’interface', 'npx', ['tsc', '--noEmit']],
  ['build de l’interface', 'npx', ['vite', 'build']],
  ['compilation de l’application', 'cargo', ['build', '--manifest-path', 'src-tauri/Cargo.toml']],
]

for (const [label, command, args] of steps) {
  const result = spawnSync(command, args, { stdio: 'inherit' })
  if (result.status !== 0) {
    console.error(`\n✗ ${label} : échec (${result.status})`)
    process.exit(result.status ?? 1)
  }
  console.log(`✓ ${label}`)
}
