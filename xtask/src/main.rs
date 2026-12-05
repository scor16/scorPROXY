//! Tâches de développement de scorPROXY, sur une seule commande.
//!
//! ```text
//! cargo xtask ci       # format, clippy, tests (ce que doit passer tout changement)
//! cargo xtask layers   # couches : l'interface ne dépend que du moteur, le moteur de scorproxy-core
//! ```

use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "xtask", about = "Tâches de développement de scorPROXY")]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Format, clippy et tests sur tout le workspace.
    Ci,
    /// Vérifie la règle des couches entre crates.
    Layers,
}

fn main() -> ExitCode {
    match Cli::parse().task {
        Task::Ci => ci(),
        Task::Layers => layers(),
    }
}

/// Exécute une commande cargo et rend son code de sortie.
fn run(args: &[&str]) -> Result<(), String> {
    println!("$ cargo {}", args.join(" "));
    let status = Command::new(env!("CARGO"))
        .args(args)
        .status()
        .map_err(|e| format!("cargo introuvable : {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} : échec ({status})", args.join(" ")))
    }
}

fn ci() -> ExitCode {
    let steps: [&[&str]; 4] = [
        &["fmt", "--all", "--check"],
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &["test", "--workspace"],
        &["xtask", "layers"],
    ];
    for step in steps {
        if let Err(message) = run(step) {
            eprintln!("✗ {message}");
            return ExitCode::FAILURE;
        }
    }
    println!("✓ ci (format, clippy, tests, couches)");
    ExitCode::SUCCESS
}

/// Règle des couches : `scorproxy-core` ne dépend d'aucune crate du projet, le moteur ne
/// dépend que du cœur, et l'interface ne dépend que du moteur et du cœur.
fn layers() -> ExitCode {
    match check_layers() {
        Ok(()) => {
            println!("✓ couches respectées");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("✗ {message}");
            ExitCode::FAILURE
        }
    }
}

fn check_layers() -> Result<(), String> {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("chemin du workspace")?;
    let rules: &[(&str, &[&str])] = &[
        ("crates/proxy", &[]),
        ("crates/engine", &["scorproxy-core"]),
        ("crates/control", &["scorproxy-core", "scorproxy-engine"]),
    ];
    for (dir, allowed) in rules {
        let manifest = workspace.join(dir).join("Cargo.toml");
        let text = std::fs::read_to_string(&manifest)
            .map_err(|e| format!("{} : {e}", manifest.display()))?;
        let deps = dependency_names(&text);
        for dep in deps {
            let ours = dep.starts_with("scorproxy-");
            if ours && !allowed.contains(&dep.as_str()) {
                return Err(format!(
                    "{dir} ne peut pas dépendre de {dep} (couche supérieure)"
                ));
            }
        }
    }
    Ok(())
}

/// Noms des dépendances déclarées dans un manifeste (section `[dependencies]` seule).
fn dependency_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed == "[dependencies]" || trimmed.starts_with("[dependencies.");
            continue;
        }
        if !section || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(name) = trimmed.split(['=', '.']).next() {
            names.push(name.trim().to_string());
        }
    }
    names
}
