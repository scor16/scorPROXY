//! Catalogue des commandes : identifiant, résumé et paramètres.
//!
//! Une commande existe ici avant d'exister dans l'interface : le panneau, la CLI et le canal
//! de contrôle l'appellent par son identifiant, et `cargo xtask layers` vérifie que la couche
//! interface ne fait rien d'autre que passer par ce registre.

/// Description d'une commande.
pub struct CommandSpec {
    pub id: &'static str,
    pub summary: &'static str,
    pub params: &'static [(&'static str, &'static str)],
}

pub const REGISTRY: &[CommandSpec] = &[
    CommandSpec {
        id: "app.state",
        summary: "État de l'application : proxy, panneau actif, nombre de flux, écho, CA.",
        params: &[],
    },
    CommandSpec {
        id: "proxy.start",
        summary: "Démarre le proxy d'interception sur l'adresse configurée.",
        params: &[],
    },
    CommandSpec {
        id: "proxy.listen",
        summary: "Change l'adresse d'écoute du proxy (proxy arrêté) : `127.0.0.1:8080`.",
        params: &[("listen", "adresse d'écoute")],
    },
    CommandSpec {
        id: "proxy.stop",
        summary: "Arrête le proxy d'interception.",
        params: &[],
    },
    CommandSpec {
        id: "flows.list",
        summary: "Journal complet (résumés, sans corps).",
        params: &[],
    },
    CommandSpec {
        id: "flows.get",
        summary: "Un flux avec ses messages complets.",
        params: &[("id", "identifiant du flux")],
    },
    CommandSpec {
        id: "flows.delete",
        summary: "Retire un flux du journal.",
        params: &[("id", "identifiant du flux")],
    },
    CommandSpec {
        id: "flows.clear",
        summary: "Vide le journal.",
        params: &[],
    },
    CommandSpec {
        id: "replay.draft",
        summary: "Brouillon de rejeu d'un flux capturé (méthode, URL, entêtes, corps).",
        params: &[("id", "identifiant du flux")],
    },
    CommandSpec {
        id: "replay.send",
        summary: "Envoie une requête à l'origine et renvoie la réponse.",
        params: &[("request", "requête de rejeu (objet JSON)")],
    },
    CommandSpec {
        id: "demo.seed",
        summary: "Injecte trois flux de démonstration (JSON, formulaire, 404) dans le journal.",
        params: &[],
    },
    CommandSpec {
        id: "ui.publish",
        summary: "L'interface publie la vue texte qu'elle affiche (vérification sans capture).",
        params: &[("view", "vue texte (objet JSON)")],
    },
    CommandSpec {
        id: "ui.inspect",
        summary: "Dernière vue texte publiée par l'interface.",
        params: &[],
    },
    CommandSpec {
        id: "ui.panel",
        summary: "Change le panneau actif (traffic, replay, settings).",
        params: &[("panel", "nom du panneau")],
    },
    CommandSpec {
        id: "ui.select",
        summary: "Sélectionne un flux dans le panneau Traffic (null pour vider l'inspecteur).",
        params: &[("id", "identifiant du flux, ou null")],
    },
];

/// Description d'une commande par son identifiant.
pub fn spec(id: &str) -> Option<&'static CommandSpec> {
    REGISTRY.iter().find(|spec| spec.id == id)
}
