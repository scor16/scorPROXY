# Notes de travail — scorPROXY (branche `pure`)

Architecture Rust pure, reprise des principes de Wordcraft. Complète le profil opérateur
global (typographie française, pas de commit sans accord explicite).

## Règles du projet

- **Tout passe par une commande** : une action de l'interface n'écrit l'état que par
  `scorproxy_engine::execute`. Ajouter une action, c'est ajouter une `CommandSpec` dans
  `crates/engine/src/catalog.rs` et son bras dans `execute`, puis l'appeler depuis la CLI
  ou l'interface. Jamais de logique d'état dans la couche interface.
- **Un changement se vérifie sans souris** : `cargo run -p scorproxy-cli -- run …` renvoie
  du JSON. Pour l'interface graphique, `cargo xtask ci` doit passer.
- **Couches** : `crates/proxy` ne dépend d'aucune crate du projet, `crates/engine` dépend du
  cœur seulement, l'interface dépendra du moteur et du cœur. `cargo xtask layers` le vérifie.
- **Pas de panique hors des tests**, pas de `unsafe`.
- Un commit par fonctionnalité qui fonctionne, message à l'impératif, attribution en pied.
- La fusion sur `main` est décidée par Tom.

## Vérification

```sh
cargo xtask ci                     # format, clippy, tests, couches
cargo run -p scorproxy-cli -- commands          # catalogue
cargo run -p scorproxy-cli -- run app.state     # état
```

Serveur d'écho pour les tests : `cargo run -p scorproxy-core --bin echo -- 127.0.0.1:8888`.

## Pilotage d'une instance

`scorproxy-cli serve` ouvre le canal de contrôle sur `127.0.0.1:7981`. Le jeton est écrit dans
`~/Library/Application Support/scorPROXY/control-key` (droits 600) et réutilisé.

```sh
./target/debug/scorproxy-cli ctl app.state
./target/debug/scorproxy-cli ctl proxy.start
./target/debug/scorproxy-cli ctl flows.list
```

Une ligne JSON par requête : `{"id":1,"method":"execute","params":{"command":"flows.list","params":null}}`.
Méthodes : `auth`, `commands`, `state`, `execute`. Le canal refuse un pair hors boucle locale
et toute commande avant authentification.

## Historique

La branche `v0` garde l'application Tauri précédente (interface TypeScript), conservée comme
point de retour. Le cœur réseau et son comportement ont été repris sans modification.
