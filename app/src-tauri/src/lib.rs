// app/src-tauri/src/lib.rs — Cœur Rust de Prebench (section 4).
//
// core/      orchestrateur, routage, réseau logique
// platform/  tout ce qui dépend du système (règle 16.2.6)
// build/     build « sim » du firmware
// project/   lecture de prebench.toml, nouveaux projets depuis un modèle
// install_check.rs  vérification de l'app installée (release.yml)

mod build;
mod commands;
mod core;
mod debug;
#[cfg(feature = "diag")]
mod diag;
mod error;
mod install_check;
mod platform;
mod project;
mod session;

/// Tests : accès au processeur. Le test d'exactitude des délais (firmware en
/// priorité basse) tourne seul ; les simulations et les builds lourds des
/// autres tests prennent l'accès partagé et restent parallèles entre eux.
/// Sans cela, le résultat dépendait des tests voisins (meilleure série de
/// 100 × HAL_Delay(10) de 1 000 à 1 700 ms selon l'ordre de passage).
#[cfg(test)]
pub(crate) mod test_cpu {
    use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

    static CPU: RwLock<()> = RwLock::new(());

    /// Accès gardé, partagé ou exclusif.
    pub(crate) enum Guard {
        Shared(#[allow(dead_code)] RwLockReadGuard<'static, ()>),
        Exclusive(#[allow(dead_code)] RwLockWriteGuard<'static, ()>),
    }

    pub(crate) fn shared() -> Guard {
        Guard::Shared(CPU.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub(crate) fn exclusive() -> Guard {
        Guard::Exclusive(CPU.write().unwrap_or_else(|e| e.into_inner()))
    }
}
mod settings;
mod update;

pub fn run() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Fenêtre « Enregistrer sous » ouverte par le cœur (export série) ;
        // aucune permission de dialogue n'est donnée à l'interface.
        .plugin(tauri_plugin_dialog::init())
        .manage(commands::AppState::default())
        .manage(crate::core::sim::DisplaySink::default())
        .setup(|app| {
            // Vérification de l'app installée : sans fenêtre (install_check.rs).
            if let Some(request) = install_check::request_from_args() {
                install_check::spawn(app.handle().clone(), request);
                return Ok(());
            }
            // Fenêtre principale, déclarée avec "create": false dans tauri.conf.json.
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .cloned()
                .ok_or("fenêtre « main » absente de tauri.conf.json")?;
            let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
            #[cfg(feature = "diag")]
            let builder = builder.initialization_script(diag::PAGE_SCRIPT);
            #[cfg(feature = "diag")]
            let builder = if diag::export_dir().is_some() {
                builder.initialization_script(diag::EXPORT_SCRIPT)
            } else {
                builder
            };
            let window = builder.build()?;
            // Fenêtre réduite : plus d'images envoyées (section 11.3). WKWebView
            // et WebKitGTK passent alors la page à « hidden » (set_ui_visible),
            // mais wry ne le signale pas à WebView2 : la réduction est donc
            // aussi suivie ici, par l'API de Tauri, pour tous les systèmes.
            let watched = window.clone();
            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::Resized(_) = event {
                    let visible = !watched.is_minimized().unwrap_or(false);
                    let handle = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = tauri::Manager::state::<commands::AppState>(&handle);
                        let _ = commands::set_window_visible(&state, visible).await;
                    });
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::default_project,
            commands::open_project,
            commands::start_simulation,
            commands::stop_simulation,
            commands::reset_simulation,
            commands::set_power,
            commands::set_ui_visible,
            commands::display_channel,
            commands::get_environment,
            commands::set_environment,
            commands::pause_simulation,
            commands::resume_simulation,
            commands::component_control,
            commands::uart_send,
            commands::export_serial,
            commands::export_wiring,
            commands::export_image,
            commands::open_in_editor,
            commands::start_debug,
            commands::save_bench,
            commands::preview_states,
            commands::get_settings,
            commands::set_setting,
            commands::check_prerequisites,
            commands::list_templates,
            commands::create_project,
            update::check_update,
            update::install_update,
        ])
        .build(tauri::generate_context!());
    match result {
        Ok(app) => app.run(|handle, event| {
            if let tauri::RunEvent::Exit = event {
                let state = tauri::Manager::state::<commands::AppState>(handle);
                tauri::async_runtime::block_on(commands::shutdown(&state));
            }
        }),
        Err(e) => {
            eprintln!("Prebench n'a pas pu démarrer : {e}");
            std::process::exit(1);
        }
    }
}
