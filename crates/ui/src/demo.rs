//! Démonstration du parcours de bout en bout dans une vraie fenêtre.
//!
//! Même enchaînement que le test `parcours`, étape par étape, avec une pause entre chaque
//! pour le regarder : le pointeur passe sur la rangée, s'y pose, l'inspecteur se remplit,
//! le bouton Replay ouvre l'onglet. Le pointeur est simulé : la vraie souris de l'opérateur
//! ne bouge pas.
//!
//! ```text
//! SCORPROXY_POSITION=-2165,-1080 cargo run -p scorproxy-ui -- --demo
//! ```

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput};

use crate::App;
use crate::panels::Action;

/// Pause entre deux étapes du parcours (images à 60 Hz).
const HOLD: u32 = 70;

/// Flux que le parcours manipule : POST /form, au milieu du journal de démonstration.
const DEMO_FLOW: u64 = 2;

/// Ce que fait la démonstration à chaque étape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Arrivee,
    SurvolRangée,
    AppuiRangée,
    RelâcheRangée,
    Inspecteur,
    SurvolBoutonReplay,
    ClicBoutonReplay,
    OngletReplay,
    RelâcheOnglet,
    RetourTrafic,
    SurvolAutreRangée,
    ClicAutreRangée,
    Fin,
}

impl Step {
    fn next(self) -> Step {
        match self {
            Step::Arrivee => Step::SurvolRangée,
            Step::SurvolRangée => Step::AppuiRangée,
            Step::AppuiRangée => Step::RelâcheRangée,
            Step::RelâcheRangée => Step::Inspecteur,
            Step::Inspecteur => Step::SurvolBoutonReplay,
            Step::SurvolBoutonReplay => Step::ClicBoutonReplay,
            Step::ClicBoutonReplay => Step::OngletReplay,
            Step::OngletReplay => Step::RelâcheOnglet,
            Step::RelâcheOnglet => Step::RetourTrafic,
            Step::RetourTrafic => Step::SurvolAutreRangée,
            Step::SurvolAutreRangée => Step::ClicAutreRangée,
            Step::ClicAutreRangée => Step::Fin,
            Step::Fin => Step::Fin,
        }
    }

    fn caption(self) -> &'static str {
        match self {
            Step::Arrivee => "1 / 9 · trois flux capturés, pointeur immobile",
            Step::SurvolRangée => "2 / 9 · le pointeur survole la rangée POST /form",
            Step::AppuiRangée => "3 / 9 · appui sur la rangée",
            Step::RelâcheRangée => "4 / 9 · relâchement : la rangée est sélectionnée",
            Step::Inspecteur => "5 / 9 · l'inspecteur affiche la requête et la réponse",
            Step::SurvolBoutonReplay => "6 / 9 · le pointeur survole Replay dans l'inspecteur",
            Step::ClicBoutonReplay => "7 / 9 · clic Replay : le panneau bascule sur Replay",
            Step::OngletReplay => "8 / 9 · l'onglet du flux est actif, la requête éditable",
            Step::RelâcheOnglet => "9 / 9 · relâchement : l'onglet est prêt pour Envoyer",
            Step::RetourTrafic => "Retour sur Traffic",
            Step::SurvolAutreRangée => "Le pointeur survole une autre rangée",
            Step::ClicAutreRangée => "Un clic : l'inspecteur suit la sélection",
            Step::Fin => "Parcours terminé — la fenêtre reste ouverte",
        }
    }
}

/// Démonstration pilotée image par image : l'enchaînement avance par `advance`, une étape
/// par pause, et l'application est rendue avec des événements de pointeur simulés.
pub struct Demo {
    app: App,
    step: Step,
    /// Images restant à afficher avant l'étape suivante.
    wait: u32,
    /// Position du pointeur, pour l'afficher.
    pointer: Option<Pos2>,
    /// Le bandeau de fin est affiché : plus de nouvelle étape.
    done: bool,
}

impl eframe::App for Demo {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        self.frame(&ctx);
    }
}

impl Demo {
    pub fn new(app: App) -> Self {
        Self {
            app,
            step: Step::Arrivee,
            wait: HOLD,
            pointer: None,
            done: false,
        }
    }

    /// Rendu d'une image : joue l'événement de l'étape quand la pause est écoulée, puis rend
    /// l'application, le bandeau d'étape et le repère du pointeur simulé.
    pub fn frame(&mut self, ctx: &egui::Context) {
        if self.wait > 0 {
            self.wait -= 1;
        } else if !self.done {
            self.advance(ctx);
            self.done = self.step == Step::Fin;
        }
        self.render_with_pointer(ctx, self.pointer, None);
        self.caption(ctx);
        ctx.request_repaint();
    }

    /// Une image avec le pointeur à `at`, appuyé ou non.
    fn render_with_pointer(
        &mut self,
        ctx: &egui::Context,
        at: Option<Pos2>,
        pressed: Option<bool>,
    ) {
        // Une démonstration ouvre une vraie fenêtre : la zone d'affichage vient du contexte,
        // pas d'un rectangle fictif (sinon toute la mise en page déborde à gauche).
        let mut input = RawInput {
            screen_rect: Some(ctx.viewport_rect()),
            ..Default::default()
        };
        if let Some(at) = at {
            input.events.push(Event::PointerMoved(at));
            if let Some(pressed) = pressed {
                input.events.push(Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
        }
        let mut frame = eframe::Frame::_new_kittest();
        // Une image complète hors du rendu de la fenêtre : une racine plein écran, comme
        // ici le test parcours.
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique("demo-root"),
            egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                ctx.viewport_rect().size(),
            )),
        );
        eframe::App::ui(&mut self.app, &mut root, &mut frame);
    }

    fn switch(&mut self, next: Step) {
        self.step = next;
        self.wait = HOLD;
    }

    /// Avance d'une étape : le pointeur simulé se pose, l'état suit, et l'étape suivante
    /// n'arrive qu'après la pause. Les commandes sont appliquées tout de suite
    /// (`App::act_for_demo`) : une étape, un état.
    fn advance(&mut self, ctx: &egui::Context) {
        let step = self.step;
        let mut at: Option<Pos2> = None;
        match step {
            Step::SurvolRangée => at = self.app.hits.flow(2).map(|rect| rect.center()),
            Step::SurvolBoutonReplay => {
                at = self.app.hits.inspector_replay.map(|rect| rect.center())
            }
            Step::SurvolAutreRangée => at = self.app.hits.flow(1).map(|rect| rect.center()),
            Step::AppuiRangée | Step::RelâcheRangée => at = self.pointer,
            Step::ClicBoutonReplay | Step::ClicAutreRangée => at = self.pointer,
            Step::RetourTrafic => {
                self.app.act_for_demo(Action::SetPanel("traffic".into()));
            }
            _ => {}
        }
        if let Some(at) = at {
            self.pointer = Some(at);
            self.render_with_pointer(ctx, Some(at), None);
        }
        // Trace d'étape, pour suivre la démonstration depuis le terminal.
        self.app.trace_step(step.caption());
        match step {
            Step::RelâcheRangée => {
                // Sélection par le registre, la même commande que le relâchement d'un clic.
                self.app.act_for_demo(Action::SelectFlow(DEMO_FLOW));
            }
            Step::ClicAutreRangée => {
                self.app.act_for_demo(Action::SelectFlow(1));
            }
            Step::ClicBoutonReplay => {
                self.app.act_for_demo(Action::OpenReplay(DEMO_FLOW));
            }
            _ => {}
        }
        self.render_with_pointer(ctx, self.pointer, None);
        // Dernière image de l'étape : les commandes demandées reviennent, la vue publiée
        // (ui.inspect, canal) voit le même état que l'écran.
        self.render_with_pointer(ctx, self.pointer, None);
        self.switch(step.next());
    }

    /// Bandeau d'étape en bas de la fenêtre.
    fn caption(&self, ctx: &egui::Context) {
        let screen = ctx.viewport_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("demo-caption"),
        ));
        let rect = egui::Rect::from_min_size(
            egui::pos2(screen.left() + 18.0, screen.bottom() - 44.0),
            egui::vec2(screen.width() - 36.0, 28.0),
        );
        painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(0x25, 0x25, 0x26));
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(0x00, 0x7a, 0xcc)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.left_center() + egui::vec2(12.0, 0.0),
            egui::Align2::LEFT_CENTER,
            self.step.caption(),
            egui::FontId::new(12.0, egui::FontFamily::Proportional),
            egui::Color32::from_rgb(0xd4, 0xd4, 0xd4),
        );
    }
}
