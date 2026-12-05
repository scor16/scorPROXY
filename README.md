# scorPROXY

Proxy d'interception HTTP(S), capture et replay, en Rust.

L'application Tauri de la branche `v0` est remplacée par une architecture Rust pure, reprise
des principes de travail de [Wordcraft](https://github.com/storytold/wordcraft) :

- **un registre de commandes** : chaque action a un identifiant, des paramètres et un
  résumé (`crates/engine/src/catalog.rs`). L'interface, la CLI et le canal de contrôle
  appellent les mêmes commandes, donc tout ce que fait un bouton est scriptable.
- **un état interrogeable** : `scorproxy-cli run app.state` et `flows.list` renvoient l'état
  et le journal en JSON, sans capture d'écran.
- **des couches vérifiées** : `cargo xtask layers`, l'interface ne dépend que du moteur, le
  moteur que du cœur réseau.
- **une vérification unique** : `cargo xtask ci` (format, clippy, tests, couches).

## Structure

```
crates/proxy     couche réseau : proxy MITM, capture, replay, codec, certificats, écho
crates/engine    état de l'application et registre de commandes
crates/control   canal de contrôle JSON (boucle locale, jeton) pour piloter une instance
crates/cli       les mêmes commandes sans interface
xtask            format, clippy, tests, règle des couches
```

## Utilisation

```sh
cargo xtask ci                                   # vérification complète
cargo run -p scorproxy-cli -- commands           # catalogue des commandes
cargo run -p scorproxy-cli -- run proxy.start --wait   # proxy sur 127.0.0.1:8080
cargo run -p scorproxy-cli -- run flows.list     # journal en JSON

cargo run -p scorproxy-cli -- serve              # canal de contrôle sur 127.0.0.1:7981
cargo run -p scorproxy-cli -- ctl app.state      # état de l'instance qui sert le canal
cargo run -p scorproxy-cli -- ctl proxy.start    # commande sur l'instance en cours
```

Variables d'environnement : `SCORPROXY_LISTEN` (défaut `127.0.0.1:8080`),
`SCORPROXY_CA_DIR`, `SCORPROXY_CA_ORG`, `SCORPROXY_MAX_FLOWS`, `SCORPROXY_BYPASS`.

## État

Reprise du travail de la branche `v0` : le cœur réseau est conservé tel quel, l'interface
graphique arrive ensuite, dans sa propre crate, branchée sur le registre de commandes.
