// app/src-tauri/src/session.rs — Surveillance du dossier du projet ouvert (section 10.2, D9).
//
// L'utilisateur garde son éditeur : à chaque sauvegarde, l'app détecte le
// changement et réagit. Purement événementiel (règle 16.2.9) : le système
// signale les écritures (FSEvents, ReadDirectoryChangesW, inotify via la crate
// `notify`), rien ne tourne au repos. Les changements rapprochés (un « Tout
// enregistrer », un éditeur qui écrit puis renomme) sont regroupés pendant
// DEBOUNCE, puis traités par commands::on_project_changed :
//   - sources du firmware (.c, .h, CMakeLists.txt…) : build « sim », puis
//     rechargement du firmware si la simulation tourne ;
//   - components/<id>/view.svelte : rechargement de la vue dans l'interface ;
//   - components/<id>/model.ts ou manifest.json, prebench.toml : projet
//     relu, simulation relancée si elle tourne.
// Dossiers ignorés : cachés (.git, .vscode…) et dossiers de build.
// Une source, prebench.toml ou un modèle n'est retenu que si sa date de
// modification a changé : un événement sans écriture (attributs étendus posés
// par le système ou une synchronisation, lecture par l'éditeur) ne lance aucun
// build et ne relance pas la simulation. L'app ne modifie jamais les fichiers
// du projet.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use notify::{EventKind, RecursiveMode, Watcher};
use serde::Serialize;
use tauri::{AppHandle, Runtime};
use tokio::sync::mpsc;

use crate::error::{CoreError, CoreResult};

/// Regroupement des changements rapprochés.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// File bornée (règle 16.2.11) ; au-delà, tout est considéré comme modifié.
const WATCH_QUEUE: usize = 256;
/// Sources modifiées retenues par rafale.
const MAX_FILES: usize = 256;
/// Empreintes connues des fichiers surveillés (règle 16.2.11).
const MAX_KNOWN: usize = 20_000;
/// Taille au-delà de laquelle le contenu n'entre pas dans l'empreinte.
const HASH_MAX_BYTES: u64 = 64 * 1024;

/// Extensions des sources du firmware.
const SOURCE_EXT: &[&str] = &[
    "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "hxx", "s", "S", "inc", "cmake",
];

/// Nature d'un fichier modifié.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Firmware,
    View(String),
    Model(String),
    Project,
}

/// Changements regroupés d'une rafale de sauvegardes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Changes {
    pub firmware: bool,
    /// Composants du projet dont la vue a changé.
    pub views: BTreeSet<String>,
    /// Composants du projet dont le modèle ou le manifeste a changé.
    pub models: BTreeSet<String>,
    /// prebench.toml modifié.
    pub project: bool,
    /// Sources du firmware modifiées.
    #[serde(skip)]
    pub files: BTreeSet<PathBuf>,
    /// Chemins à l'origine de `project` et `models`, filtrés par date de
    /// modification comme les sources (keep_modified).
    #[serde(skip)]
    pub reload_files: BTreeMap<PathBuf, Change>,
    /// Plus de MAX_FILES chemins : `project` et `models` gardés sans filtre.
    #[serde(skip)]
    reload_overflow: bool,
}

impl Changes {
    fn add(&mut self, (c, path): (Change, PathBuf)) {
        match c {
            Change::Firmware => {
                self.firmware = true;
                if self.files.len() < MAX_FILES {
                    self.files.insert(path);
                }
            }
            Change::View(id) => {
                self.views.insert(id);
            }
            Change::Model(ref id) => {
                self.models.insert(id.clone());
                self.track_reload(c, path);
            }
            Change::Project => {
                self.project = true;
                self.track_reload(c, path);
            }
        }
    }

    fn track_reload(&mut self, c: Change, path: PathBuf) {
        if self.reload_files.len() < MAX_FILES {
            self.reload_files.insert(path, c);
        } else {
            self.reload_overflow = true;
        }
    }

    /// Le projet (carte, composants, câblage) doit être relu.
    pub fn needs_reload(&self) -> bool {
        self.project || !self.models.is_empty()
    }
}

/// Classe un chemin modifié du projet `root` ; None : sans effet.
pub fn classify(root: &Path, path: &Path) -> Option<Change> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let (name, dirs) = parts.split_last()?;
    if dirs.iter().any(|d| ignored_dir(d)) || name.starts_with('.') {
        return None;
    }
    if dirs.is_empty() && name == "prebench.toml" {
        return Some(Change::Project);
    }
    if dirs.is_empty() && name == "components" {
        // Dossier components/ créé ou supprimé (même raison qu'un dossier de
        // composant, ci-dessous) : le projet est relu.
        return Some(Change::Project);
    }
    if dirs.len() == 1 && dirs[0] == "components" && Path::new(name).extension().is_none() {
        // Dossier de composant créé ou supprimé : sous Linux (inotify), un
        // fichier écrit aussitôt dedans peut échapper à la surveillance, qui
        // n'y est posée qu'après l'annonce du dossier. Le projet est relu.
        return Some(Change::Model(name.clone()));
    }
    if dirs.first().map(String::as_str) == Some("components") {
        let id = dirs.get(1)?.clone();
        if dirs.len() != 2 {
            return None;
        }
        return match name.as_str() {
            "view.svelte" => Some(Change::View(id)),
            "model.ts" | "manifest.json" => Some(Change::Model(id)),
            _ => None,
        };
    }
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy());
    let source = ext.is_some_and(|e| SOURCE_EXT.contains(&e.as_ref()));
    (source || name == "CMakeLists.txt").then_some(Change::Firmware)
}

/// Dossiers cachés et dossiers de build (build, build-sim, cmake-build-debug…).
fn ignored_dir(name: &str) -> bool {
    name.starts_with('.')
        || name == "build"
        || name.starts_with("build-")
        || name.starts_with("cmake-build-")
}

/// Surveillance active d'un projet ; arrêtée quand la session est abandonnée.
pub struct Session {
    pub dir: PathBuf,
    _watcher: notify::RecommendedWatcher,
    task: tauri::async_runtime::JoinHandle<()>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Démarre la surveillance de `dir` ; chaque rafale de changements est
/// confiée à `on_change`.
pub fn start<R, F, Fut>(app: AppHandle<R>, dir: PathBuf, on_change: F) -> CoreResult<Session>
where
    R: Runtime,
    F: Fn(AppHandle<R>, PathBuf, Changes) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send,
{
    // macOS signale les chemins canoniques (/private/var… pour /var…).
    let canonical = dunce::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
    // Empreintes (dates, tailles, contenus) relevées AVANT d'enregistrer la surveillance :
    // une sauvegarde faite juste après start() est comparée à la date
    // d'origine et lance bien un build. Relevées après (tâche de fond, avant
    // le 19 novembre 2026), elles pouvaient déjà contenir la nouvelle date :
    // la sauvegarde passait pour un événement sans écriture et était ignorée
    // (test debug_session_save_builds_without_reload, instable sous Linux).
    // Une écriture entre ce relevé et watch() n'est pas vue : elle précède
    // l'ouverture du projet. Quelques dizaines de ms pour un projet CubeMX.
    let mut known = scan_known(&canonical);
    let (tx, mut rx) = mpsc::channel::<(Change, PathBuf)>(WATCH_QUEUE);
    let overflow = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&overflow);
    let (root_a, root_b) = (canonical.clone(), dir.clone());
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(event) = res else { return };
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        for path in &event.paths {
            let change = classify(&root_a, path).or_else(|| classify(&root_b, path));
            if let Some(c) = change {
                if tx.try_send((c, path.clone())).is_err() {
                    flag.store(true, Ordering::Relaxed);
                }
            }
        }
    })
    .map_err(|e| CoreError::Watch(e.to_string()))?;
    watcher
        .watch(&canonical, RecursiveMode::Recursive)
        .map_err(|e| CoreError::Watch(e.to_string()))?;

    let project = dir.clone();
    let task = tauri::async_runtime::spawn(async move {
        while let Some(first) = rx.recv().await {
            let mut changes = Changes::default();
            changes.add(first);
            loop {
                tokio::select! {
                    () = tokio::time::sleep(DEBOUNCE) => break,
                    next = rx.recv() => match next {
                        Some(c) => changes.add(c),
                        None => return,
                    },
                }
            }
            if overflow.swap(false, Ordering::Relaxed) {
                changes.firmware = true;
                changes.project = true;
            } else {
                keep_modified(&mut changes, &mut known);
            }
            if changes == Changes::default() {
                continue; // aucun fichier réellement modifié
            }
            on_change(app.clone(), project.clone(), changes).await;
        }
    });
    Ok(Session {
        dir,
        _watcher: watcher,
        task,
    })
}

/// Empreinte d'un fichier ou d'un dossier surveillé : date de modification,
/// taille et, pour un fichier d'au plus HASH_MAX_BYTES, contenu haché. La date
/// seule ne suffit pas : sous Windows, elle avance par pas d'environ 15,6 ms
/// (2 s sur FAT), et deux écritures rapprochées pouvaient recevoir la même
/// date ; la seconde, une vraie sauvegarde, était alors ignorée. Un événement
/// sans écriture (attribut étendu, ouverture) garde la même empreinte.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    content: Option<u64>,
}

/// None : chemin disparu.
fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    let content = (meta.is_file() && meta.len() <= HASH_MAX_BYTES)
        .then(|| std::fs::read(path).ok())
        .flatten()
        .map(|bytes| {
            use std::hash::{Hash, Hasher};
            let mut h = std::hash::DefaultHasher::new();
            bytes.hash(&mut h);
            h.finish()
        });
    Some(Stamp {
        modified: meta.modified().ok(),
        len: meta.len(),
        content,
    })
}

/// Ne garde que les sources, prebench.toml et modèles dont l'empreinte a
/// changé (un dossier de composant créé ou supprimé change de date, ou
/// disparaît).
fn keep_modified(changes: &mut Changes, known: &mut HashMap<PathBuf, Option<Stamp>>) {
    let mut modified = |f: &PathBuf| {
        let now = stamp(f);
        let changed = known.get(f) != Some(&now);
        if known.len() < MAX_KNOWN || known.contains_key(f) {
            known.insert(f.clone(), now);
        }
        changed
    };
    changes.files.retain(&mut modified);
    changes.firmware = !changes.files.is_empty();
    if changes.reload_overflow {
        return;
    }
    changes.reload_files.retain(|f, _| modified(f));
    changes.project = changes.reload_files.values().any(|c| *c == Change::Project);
    changes.models = changes
        .reload_files
        .values()
        .filter_map(|c| match c {
            Change::Model(id) => Some(id.clone()),
            _ => None,
        })
        .collect();
}

/// Empreintes, à l'ouverture, des fichiers et dossiers dont la modification
/// lance un build ou relance la simulation (projet CubeMX avec Drivers/ :
/// environ 90 fichiers, 1,3 Mo lus).
fn scan_known(root: &Path) -> HashMap<PathBuf, Option<Stamp>> {
    let mut known = HashMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if known.len() >= MAX_KNOWN {
                return known;
            }
            let path = entry.path();
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            if is_dir {
                let name = entry.file_name();
                if ignored_dir(&name.to_string_lossy()) {
                    continue;
                }
                stack.push(path.clone());
            }
            if matches!(
                classify(root, &path),
                Some(Change::Firmware | Change::Model(_) | Change::Project)
            ) {
                known.insert(path.clone(), stamp(&path));
            }
        }
    }
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classification() {
        let root = Path::new("/p");
        let c = |rel: &str| classify(root, &root.join(rel));
        assert_eq!(c("Core/Src/main.c"), Some(Change::Firmware));
        assert_eq!(c("Core/Inc/main.h"), Some(Change::Firmware));
        assert_eq!(c("CMakeLists.txt"), Some(Change::Firmware));
        assert_eq!(c("cmake/gcc.cmake"), Some(Change::Firmware));
        assert_eq!(c("prebench.toml"), Some(Change::Project));
        assert_eq!(
            c("components/pot/view.svelte"),
            Some(Change::View("pot".into()))
        );
        assert_eq!(
            c("components/pot/model.ts"),
            Some(Change::Model("pot".into()))
        );
        assert_eq!(
            c("components/pot/manifest.json"),
            Some(Change::Model("pot".into()))
        );
        assert_eq!(c("components/component-api.d.ts"), None);
        assert_eq!(c("components/probe"), Some(Change::Model("probe".into())));
        assert_eq!(c("components"), Some(Change::Project));
        assert_eq!(c("components/pot/notes.md"), None);
        assert_eq!(c("build/main.c.o"), None);
        assert_eq!(c("build-sim/x.c"), None);
        assert_eq!(c("cmake-build-debug/a.c"), None);
        assert_eq!(c(".git/index"), None);
        assert_eq!(c("Core/Src/.main.c.swp"), None);
        assert_eq!(c("README.md"), None);
        assert_eq!(c("sub/prebench.toml"), None);
        assert_eq!(classify(root, Path::new("/other/main.c")), None);
    }

    /// Sauvegarde juste après le démarrage de la surveillance : vue comme une
    /// modification (dates relevées avant watch()). Le relevé en tâche de fond
    /// pouvait la manquer (course, test de débogage instable sous Linux).
    /// Répété pour qu'une course réapparue ait toutes les chances d'être vue.
    #[test]
    fn save_right_after_start_is_seen() {
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("app simulée");
        for round in 0..5 {
            let root = std::env::temp_dir()
                .join(format!("pb-session-start-{}-{round}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("Core/Src")).expect("dossier");
            let main_c = root.join("Core/Src/main.c");
            std::fs::write(&main_c, "int main(void) { return 0; }\n").expect("source");
            let (tx, rx) = std::sync::mpsc::channel::<Changes>();
            let tx = std::sync::Mutex::new(tx);
            let session = tauri::async_runtime::block_on(async {
                start(app.handle().clone(), root.clone(), move |_, _, changes| {
                    let _ = tx.lock().map(|t| t.send(changes));
                    async {}
                })
            })
            .expect("surveillance");
            std::fs::write(&main_c, "int main(void) { return 1; }\n").expect("sauvegarde");
            let changes = rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| panic!("sauvegarde manquée (tour {round})"));
            assert!(changes.firmware, "tour {round} : {changes:?}");
            drop(session);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// Deux écritures avec la même date (pas de 15,6 ms de Windows, 2 s sur
    /// FAT) : la seconde est vue si la taille ou le contenu change ; un
    /// événement sans écriture ne l'est pas.
    #[test]
    fn save_with_same_mtime_is_seen() {
        let root = std::env::temp_dir().join(format!("pb-session-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Core/Src")).expect("dossier");
        let main_c = root.join("Core/Src/main.c");
        let same_date = SystemTime::now() - Duration::from_secs(60);
        let write_at = |text: &str| {
            std::fs::write(&main_c, text).expect("source");
            std::fs::File::options()
                .write(true)
                .open(&main_c)
                .and_then(|f| f.set_modified(same_date))
                .expect("date");
        };
        write_at("int main(void) { return 0; }\n");
        let mut known = scan_known(&root);
        let saved = |known: &mut HashMap<PathBuf, Option<Stamp>>| {
            let mut c = Changes::default();
            c.add((Change::Firmware, main_c.clone()));
            keep_modified(&mut c, known);
            c.firmware
        };
        assert!(!saved(&mut known), "rien d'écrit : ignoré");
        write_at("int main(void) { return 1; }\n");
        assert!(saved(&mut known), "même date, même taille, autre contenu");
        write_at("int main(void) { return 10; }\n");
        assert!(saved(&mut known), "même date, autre taille");
        assert!(!saved(&mut known), "événement suivant sans écriture");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Événement sans écriture (attribut étendu, par exemple) sur prebench.toml
    /// ou un modèle : la simulation n'est pas relancée.
    #[test]
    fn reload_needs_new_mtime() {
        let root = std::env::temp_dir().join(format!("pb-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("components/pot")).expect("dossier");
        let toml = root.join("prebench.toml");
        let model = root.join("components/pot/model.ts");
        std::fs::write(&toml, "a").expect("toml");
        std::fs::write(&model, "a").expect("modèle");
        let mut known = scan_known(&root);
        let burst = |items: &[(Change, &Path)]| {
            let mut c = Changes::default();
            for (k, p) in items {
                c.add((k.clone(), p.to_path_buf()));
            }
            c
        };

        let mut c = burst(&[
            (Change::Project, &toml),
            (Change::Model("pot".into()), &model),
        ]);
        keep_modified(&mut c, &mut known);
        assert!(!c.needs_reload(), "dates inchangées : rien à relancer");

        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&toml)
            .and_then(|f| f.set_modified(later))
            .expect("date");
        let mut c = burst(&[
            (Change::Project, &toml),
            (Change::Model("pot".into()), &model),
        ]);
        keep_modified(&mut c, &mut known);
        assert!(c.project && c.models.is_empty());

        std::fs::create_dir_all(root.join("components/led")).expect("dossier");
        let led = root.join("components/led");
        let mut c = burst(&[(Change::Model("led".into()), &led)]);
        keep_modified(&mut c, &mut known);
        assert_eq!(c.models.iter().collect::<Vec<_>>(), ["led"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
