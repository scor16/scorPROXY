# Notes de travail — scorPROXY

Instructions pour les agents qui travaillent sur ce dépôt. Elles complètent le profil
opérateur global (typographie française : pas de guillemets, pas de point-virgule, pas de tiret
cadratin en cours de phrase) et elles priment sur les habitudes de l'outil.

## Workflow Git

- Branche de travail : `pure` (architecture Rust pure), poussée sur `origin`. La branche `v0`
  garde l'application Tauri précédente comme point de retour.
- **La fusion sur `main` est décidée par Tom.** Ne jamais fusionner ni pousser `main` sans un
  accord explicite pour ce merge précis.
- **Un commit par fonctionnalité, amélioration ou correctif qui fonctionne.** Tom autorise le
  commit et le push à ce moment-là : vérifier que ça tourne, commiter, pousser, continuer.
  Pas de commit fourre-tout en fin de session, pas de code écrit sans son accord préalable.
- Message à l'impératif, une ligne de résumé (`ui : …`, `replay : …`, `contrôle : …`), le
  pourquoi en corps, et l'attribution en pied :
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Architecture : les règles du projet

Calquée sur le workflow de [Wordcraft](https://github.com/storytold/wordcraft). Ce qui rend
le projet testable tient en quatre règles.

1. **Tout passe par une commande.** Une action de l'interface n'écrit l'état que par
   `scorproxy_engine::execute`. Ajouter une action, c'est ajouter une `CommandSpec` dans
   `crates/engine/src/catalog.rs` et son bras dans `execute`, puis l'appeler depuis la CLI,
   le canal de contrôle ou l'interface. Jamais de logique d'état dans la couche interface.
2. **Un état interrogeable, pas une capture d'écran.** L'interface publie ce qu'elle affiche
   par `ui.publish` (panneau, lignes du journal, sélection, inspecteur, onglets). Un agent
   vérifie par `ui.inspect` et `app.state`, jamais par screenshot : une capture ne dit pas
   quel état est affiché, elle cache les erreurs, et elle prend l'écran de l'opérateur.
3. **Des couches vérifiées.** `crates/proxy` ne dépend d'aucune crate du projet, `crates/engine`
   dépend du cœur seulement, `crates/control` du cœur et du moteur, `crates/ui` du moteur et du
   cœur. `cargo xtask layers` le vérifie.
4. **Pas de panique hors des tests, pas de `unsafe`.** Fixer un signal de lint, jamais le
   désactiver, sauf dépréciation documentée et commentée.

```
crates/proxy     couche réseau : proxy MITM, capture, replay, codec, certificats, écho
crates/engine    état de l'application, registre de commandes, flux de démonstration
crates/control   canal de contrôle JSON local (boucle locale, jeton)
crates/cli       les mêmes commandes sans interface
crates/ui        interface native egui, outil de capture hors écran (exemple)
xtask            format, clippy, tests, règle des couches
```

## Vérification

```sh
cargo xtask ci                                     # format, clippy, tests, couches
cargo run -p scorproxy-cli -- commands             # catalogue des commandes
cargo run -p scorproxy-cli -- run app.state        # état de l'application
cargo run -p scorproxy-cli -- run demo.seed        # trois flux de démonstration
cargo run -p scorproxy-cli -- run ui.inspect       # ce que l'interface affiche, en JSON
cargo test -p scorproxy-ui                         # parcours de bout en bout hors écran
cargo run -p scorproxy-core --bin echo -- 127.0.0.1:8888   # cible de test HTTP
```

## Pilotage d'une instance

`scorproxy-cli serve` ouvre le canal de contrôle sur `127.0.0.1:7981`. Le jeton est écrit
dans `~/Library/Application Support/scorPROXY/control-key` (droits 600) et réutilisé.

```sh
./target/debug/scorproxy-cli ctl app.state
./target/debug/scorproxy-cli ctl ui.inspect
./target/debug/scorproxy-cli ctl proxy.start
./target/debug/scorproxy-cli ctl flows.list
```

Le protocole est une ligne JSON par requête : `{"id":1,"method":"execute",
"params":{"command":"flows.list","params":null}}`. Méthodes : `auth`, `commands`, `state`,
`execute`. Le canal refuse un pair hors boucle locale et toute commande avant authentification.

## Parcours de bout en bout

Toute modification de l'interface se vérifie par `cargo test -p scorproxy-ui` : le test
`parcours` (`crates/ui/tests/parcours.rs`) rend l'interface hors écran avec un vrai pointeur
simulé et vérifie l'enchaînement complet.

1. Trois flux arrivent dans le journal.
2. Un clic sur une rangée sélectionne le flux et l'inspecteur affiche sa requête et sa réponse.
3. `replay.draft` ouvre un onglet et ramène sur le panneau Replay.
4. Un second clic dans le journal suit encore la rangée visée.
5. Un clic sur un onglet du replay le réactive.

Les positions de clic ne sont pas devinées : elles viennent des rectangles relevés à l'image
(`App::hits`), et l'état attendu est lu dans la vue publiée (`ui.inspect`). Si une modification
casse un pas, le test échoue avant tout commit.

## Voir le parcours

```sh
SCORPROXY_POSITION=-2165,-1080 cargo run -p scorproxy-ui -- --demo
```

La fenêtre rejoue l'enchaînement du test, étape par étape, avec un pointeur simulé (la
vraie souris ne bouge pas) et un bandeau d'étape en bas. `--demo --control 127.0.0.1:7981`
ouvre aussi le canal pour suivre l'état par `ui.inspect`. `SCORPROXY_TRACE=1` journalise
chaque étape dans le terminal.

## Interface

- Panneaux : Traffic (journal + inspecteur), Replay (onglets), Réglages.
- Thème : les couleurs viennent de `crates/ui/src/theme.rs`, jamais en dur dans un panel.
- Capture hors écran pour la documentation visuelle seulement :
  `cargo run -p scorproxy-ui --example shot -- /tmp/ui.png [flux|replay|settings]`. Ce n'est
  pas une vérification de comportement.
- L'application se lance par `cargo run -p scorproxy-ui`. Rien n'est installé dans
  `/Applications` pendant le développement.

## Pièges connus

- Un panneau ne doit pas remonter un contenu déjà monté sans raison : le journal et
  l'inspecteur gardent leur état, une vue remontée dans le même constructeur a déjà écrasé
  un journal rempli.
- Deux zones défilantes imbriquées sans identité se disputent la même clé egui : donner un
  `id_salt` à chaque zone.
- L'interface Tauri de `v0` exige l'origine `tauri://localhost` pour l'IPC, la servir en HTTP
  fait refuser les commandes par l'ACL. Ce n'est plus le cas ici, l'interface est native.
- `eframe` 0.38 dépend d'une version de `pollster` absente de l'index consultable ici : la
  branche `pure` reste sur `eframe` 0.32, dont le trait `App` s'appelle `update`.
