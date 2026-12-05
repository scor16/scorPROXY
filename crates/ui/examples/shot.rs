//! Capture de l'interface hors écran, sans fenêtre visible : preuve de rendu pour les tests.
//!
//! ```text
//! cargo run -p scorproxy-ui --example shot -- /tmp/scorproxy-ui.png [flux|replay|settings]
//! ```
//!
//! Le panneau demandé est rendu une image, capturé par egui (`ViewportCommand::Screenshot`),
//! puis écrit en PNG ; le processus se termine.

use std::sync::{Arc, Mutex};

use eframe::egui;
use scorproxy_core::settings::Settings;
use scorproxy_engine::AppState;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .unwrap_or_else(|| "/tmp/scorproxy-ui.png".into());
    let panel = args.next().unwrap_or_else(|| "flux".into());
    let state = AppState::new(Settings::from_env());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_visible(false),
        ..Default::default()
    };
    eframe::run_native(
        "scorPROXY-shot",
        options,
        Box::new(move |cc| {
            let inner = scorproxy_ui::App::new(state);
            if panel != "vide" {
                // Flux de démonstration : la capture montre l'inspecteur avec un vrai flux.
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                if let Ok(runtime) = runtime {
                    let _ = runtime.block_on(scorproxy_engine::execute(
                        &inner.state(),
                        "demo.seed",
                        &serde_json::Value::Null,
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
                inner.select_last();
            }
            if panel == "replay" {
                scorproxy_ui::App::open_panel(&inner, "replay");
            } else if panel == "settings" {
                scorproxy_ui::App::open_panel(&inner, "settings");
            }
            cc.egui_ctx.request_repaint();
            Ok(Box::new(Shot {
                inner,
                path: path.clone(),
                requested: false,
                done: Arc::new(Mutex::new(false)),
            }))
        }),
    )
    .expect("capture");
}

struct Shot {
    inner: scorproxy_ui::App,
    path: String,
    requested: bool,
    done: Arc<Mutex<bool>>,
}

impl eframe::App for Shot {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.inner.update(ctx, frame);
        // Trois images : le temps que l'état du moteur et le journal arrivent.
        if !self.requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.requested = true;
        }
        let image = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [width, height] = image.size;
            let mut bytes = Vec::with_capacity(width * height * 4);
            for pixel in image.pixels.iter() {
                bytes.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b(), pixel.a()]);
            }
            match image::RgbaImage::from_raw(width as u32, height as u32, bytes) {
                Some(buffer) => {
                    let _ = buffer.save(&self.path);
                    println!("{} {}×{}", self.path, width, height);
                }
                None => eprintln!("capture : dimensions incohérentes"),
            }
            *self.done.lock().expect("état") = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
