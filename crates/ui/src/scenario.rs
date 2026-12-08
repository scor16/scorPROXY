//! Scénario de démonstration : des commandes du registre rejouées dans la fenêtre vivante,
//! une étape par pause, pour capturer un état précis sans clic ni commande externe.
//!
//! ```text
//! SCORPROXY_POSITION=-2165,-1080 cargo run -p scorproxy-ui -- --scenario /tmp/etat.txt
//! ```
//!
//! Une ligne par commande, `id {params}` en JSON facultatif, plus `sleep <millisecondes>`
//! et des lignes vides ou `#` ignorées. La fenêtre reste ouverte sur le dernier état.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::App;
use crate::panels::Action;

/// Une étape du scénario.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Commande du registre (`replay.draft { "id": 1 }`).
    Run(String, serde_json::Value),
    /// Pause avant l'étape suivante.
    Sleep(Duration),
}

/// Lit un scénario lignes par lignes.
pub fn parse(text: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(millis) = line.strip_prefix("sleep ") {
            if let Ok(millis) = millis.trim().parse::<u64>() {
                steps.push(Step::Sleep(Duration::from_millis(millis)));
            }
            continue;
        }
        let (id, params) = match line.split_once(char::is_whitespace) {
            Some((id, rest)) => (id, rest.trim()),
            None => (line, ""),
        };
        let params = if params.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(params).unwrap_or(serde_json::Value::Null)
        };
        steps.push(Step::Run(id.to_string(), params));
    }
    steps
}

/// Déroulé du scénario, image par image.
pub struct Scenario {
    app: App,
    steps: Vec<Step>,
    next: usize,
    /// Étape suivante autorisée.
    due: Instant,
}

impl Scenario {
    pub fn new(app: App, steps: Vec<Step>) -> Self {
        Self {
            app,
            steps,
            next: 0,
            due: Instant::now() + Duration::from_millis(800),
        }
    }

    /// Applique l'étape quand son heure est venue.
    fn step(&mut self) {
        if self.next >= self.steps.len() || Instant::now() < self.due {
            return;
        }
        match self.steps[self.next].clone() {
            Step::Sleep(duration) => self.due = Instant::now() + duration,
            Step::Run(id, params) => {
                if id == "replay.send" {
                    // Envoi du brouillon de l'onglet actif, avec attente de la réponse.
                    self.app.send_active();
                } else if let Some(action) = action_of(&id, &params) {
                    self.app.act_for_demo(action);
                }
                self.due = Instant::now() + Duration::from_millis(800);
            }
        }
        self.next += 1;
    }
}

/// Commande du registre ramenée à l'action correspondante, seule voie d'affichage.
fn action_of(id: &str, params: &serde_json::Value) -> Option<Action> {
    Some(match id {
        "replay.draft" => Action::OpenReplay(params.get("id")?.as_u64()?),
        "replay.send" => return None,
        "ui.select" => Action::SelectFlow(params.get("id")?.as_u64()?),
        "ui.panel" => Action::SetPanel(params.get("panel")?.as_str()?.to_string()),
        // Les autres commandes n'ont pas d'état de fenêtre à montrer : le journal et le
        // proxy sont déjà rendus à l'image suivante.
        _ => return None,
    })
}

impl eframe::App for Scenario {
    fn ui(&mut self, root: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.step();
        eframe::App::ui(&mut self.app, root, frame);
        root.ctx().request_repaint_after(Duration::from_millis(50));
    }
}
