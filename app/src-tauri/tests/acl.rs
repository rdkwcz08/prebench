// app/src-tauri/tests/acl.rs — Liste fermée des commandes (section 11.4), sans imiter Tauri.
//
// Une commande du cœur n'est accessible à l'interface que si elle est déclarée
// à trois endroits : enregistrée (generate_handler! de src/lib.rs), listée dans
// build.rs (permission « allow-<commande> ») et accordée à la fenêtre
// (capabilities/default.json). Un oubli ne casse ni la compilation ni les tests
// de l'interface (IPC imitée) : l'appel est refusé par Tauri dans la vraie app
// (export de la liste de câblage, 0.2.5 → corrigé le 19 novembre 2026).
// Ce test lit les fichiers et vérifie aussi que chaque commande appelée par
// l'interface (invoke('…') ou nom passé à une fonction d'export) existe.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{} : {e}", path.display()))
}

/// Mots entre guillemets « "…" » d'un bloc de texte.
fn quoted(block: &str) -> BTreeSet<String> {
    block
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

/// Commandes enregistrées : « module::commande » dans generate_handler! (commands::, update::).
fn registered() -> BTreeSet<String> {
    let lib = read(&root().join("src/lib.rs"));
    let start = lib.find("generate_handler![").expect("generate_handler!");
    let end = start + lib[start..].find(']').expect("fin de generate_handler!");
    lib[start + "generate_handler![".len()..end]
        .split(',')
        .filter_map(|item| item.trim().rsplit("::").next().map(str::trim))
        .filter(|name| !name.is_empty() && !name.starts_with("//"))
        .map(str::to_string)
        .collect()
}

/// Liste COMMANDS de build.rs.
fn listed() -> BTreeSet<String> {
    let build = read(&root().join("build.rs"));
    let start = build.find("const COMMANDS").expect("COMMANDS");
    let end = start + build[start..].find("];").expect("fin de COMMANDS");
    quoted(&build[start..end])
}

/// Permissions « allow-<commande> » de la capacité de la fenêtre.
fn allowed() -> BTreeSet<String> {
    let cap = read(&root().join("capabilities/default.json"));
    quoted(&cap)
        .into_iter()
        .filter_map(|p| p.strip_prefix("allow-").map(|c| c.replace('-', "_")))
        .collect()
}

/// Fichiers .ts et .svelte de l'interface.
fn ui_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("dossier de l'interface").flatten() {
        let path = entry.path();
        if path.is_dir() {
            ui_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "ts" || e == "svelte") {
            out.push(path);
        }
    }
}

/// Mots « 'commande' » qui suivent un appel invoke( ou saveExport( dans le code de l'interface.
fn called_by_ui() -> BTreeSet<(String, String)> {
    let mut files = Vec::new();
    ui_sources(&root().join("../ui"), &mut files);
    let mut out = BTreeSet::new();
    for file in files {
        let text = read(&file);
        for marker in ["invoke(", "invoke<", "saveExport("] {
            for (at, _) in text.match_indices(marker) {
                // Premier littéral '…' dans les 60 caractères suivants (types génériques compris).
                let tail: String = text[at..].chars().take(60).collect();
                let Some(open) = tail.find('\'') else {
                    continue;
                };
                let rest = &tail[open + 1..];
                let Some(close) = rest.find('\'') else {
                    continue;
                };
                let name = &rest[..close];
                if !name.is_empty()
                    && !name.contains(':')
                    && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                {
                    let shown = file
                        .strip_prefix(root())
                        .unwrap_or(&file)
                        .display()
                        .to_string();
                    out.insert((name.to_string(), shown));
                }
            }
        }
    }
    out
}

#[test]
fn registered_commands_are_listed_and_allowed() {
    let (registered, listed, allowed) = (registered(), listed(), allowed());
    assert!(!registered.is_empty());
    let missing_build: Vec<_> = registered.difference(&listed).collect();
    let missing_cap: Vec<_> = registered.difference(&allowed).collect();
    let stale_build: Vec<_> = listed.difference(&registered).collect();
    let stale_cap: Vec<_> = allowed.difference(&registered).collect();
    assert!(
        missing_build.is_empty() && missing_cap.is_empty(),
        "commandes enregistrées mais refusées par Tauri dans la vraie app :\n  absentes de build.rs (COMMANDS) : {missing_build:?}\n  absentes de capabilities/default.json : {missing_cap:?}"
    );
    assert!(
        stale_build.is_empty() && stale_cap.is_empty(),
        "commandes déclarées mais non enregistrées : build.rs {stale_build:?}, capacité {stale_cap:?}"
    );
}

#[test]
fn every_command_called_by_the_ui_exists() {
    let registered = registered();
    let calls = called_by_ui();
    assert!(
        calls.iter().any(|(c, _)| c == "export_wiring"),
        "le relevé des appels de l'interface ne trouve plus export_wiring : {calls:?}"
    );
    let unknown: Vec<_> = calls
        .iter()
        .filter(|(c, _)| !registered.contains(c))
        .collect();
    assert!(
        unknown.is_empty(),
        "commandes appelées par l'interface mais absentes du cœur : {unknown:?}"
    );
}
