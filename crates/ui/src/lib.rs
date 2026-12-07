//! Interface scorPROXY : fenêtre native (egui, sans webview).
//!
//! Les panels ne modifient l'état que par `scorproxy_engine::execute` : le journal, le
//! panneau actif et le proxy passent tous par le registre de commandes, ce qui rend chaque
//! action vérifiable par la CLI et le canal de contrôle.

pub mod app;
pub mod demo;
pub mod editor;
pub mod fmt;
pub mod panels;
pub mod scenario;
pub mod split;
pub mod theme;

pub use app::App;
