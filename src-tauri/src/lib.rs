mod audio;
mod audio_tools;
mod commands;
mod convert;
mod db;
mod engine;
mod error;
mod models;
mod process;
mod realtime;
mod rows;
mod security;
mod state;
mod storage;
mod training;
mod tts;

use crate::db::Db;
use crate::engine::EnginePaths;
use crate::state::{
    archive_database_backup, load_settings, recover_interrupted_jobs, write_version_marker,
    AppState,
};
use crate::storage::{
    clean_path, default_storage_root, normalize_storage_root, read_bootstrap, Storage,
};
use std::sync::Arc;
use tauri::Manager;

fn open_initial_storage() -> Result<(Storage, Arc<Db>), String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Some(saved) = read_bootstrap() {
        if let Ok(p) = normalize_storage_root(&saved) {
            candidates.push(p);
        }
    }
    candidates.push(default_storage_root());
    let mut last_error = String::new();
    for root in candidates {
        let storage = Storage::new(root);
        if let Err(e) = storage.ensure() {
            last_error = format!("{}: {e}", clean_path(&storage.root));
            continue;
        }
        match Db::open(&storage.db_path()) {
            Ok(db) => return Ok((storage, Arc::new(db))),
            Err(e) => {
                last_error = format!("{}: {e}", clean_path(&storage.db_path()));
            }
        }
    }
    Err(format!(
        "No se pudo inicializar el almacenamiento local: {last_error}"
    ))
}

/// Detiene los procesos secundarios de la aplicación antes de salir.
/// Idempotente: se puede llamar varias veces sin efectos adversos.
pub fn shutdown_background_work(state: &Arc<AppState>) {
    crate::audio_tools::shutdown(state);
    if state.realtime.is_active() {
        let _ = crate::realtime::stop(state);
    }
    crate::training::shutdown_active(state);
    crate::process::manager().shutdown_all();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let (storage, db) =
                open_initial_storage().map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            recover_interrupted_jobs(&db);
            let settings = load_settings(&db, &storage);
            let engine = EnginePaths::discover();
            write_version_marker(
                &storage,
                &format!(
                    "Par2 RVC {}\nAlmacenamiento: {}\nMotor: {}\nDesarrollado por: andrespar2\n",
                    env!("CARGO_PKG_VERSION"),
                    clean_path(&storage.root),
                    clean_path(&engine.engine_dir)
                ),
            );
            let state = Arc::new(AppState::new(storage.clone(), db.clone(), settings, engine));
            let _ = state.handle.set(app.handle().clone());
            app.manage(state.clone());
            let _ = archive_database_backup(&storage);
            state.log_activity(
                "system",
                "Aplicacion iniciada",
                &format!(
                    "Par2 RVC {} · almacenamiento {}",
                    env!("CARGO_PKG_VERSION"),
                    clean_path(&storage.root)
                ),
                "info",
            );
            state.spawn_engine_probe();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Sistema y configuracion
            commands::system::get_settings,
            commands::system::save_settings,
            commands::system::list_audio_devices,
            commands::system::get_waveform,
            commands::system::get_audio_info,
            commands::system::copy_file,
            commands::system::refresh_engine_probe,
            commands::system::get_engine_probe,
            commands::system::get_system_status,
            commands::system::change_storage_root,
            // Biblioteca de personajes y modelos
            commands::library::list_characters,
            commands::library::list_models,
            commands::library::create_character,
            commands::library::update_character,
            commands::library::delete_character,
            commands::library::duplicate_character,
            commands::library::set_character_avatar,
            commands::library::set_active_model,
            commands::library::import_model,
            commands::library::verify_model_integrity,
            commands::library::export_model,
            commands::library::export_character,
            commands::library::delete_model,
            // Datasets y entrenamiento
            commands::training::scan_audio_folder,
            commands::training::import_dataset_files,
            commands::training::list_datasets,
            commands::training::delete_dataset,
            commands::training::start_training_job,
            commands::training::get_training_state,
            commands::training::training_control,
            commands::training::resume_training_job,
            commands::training::get_training_log,
            // Conversion de grabaciones
            commands::conversion::convert_files,
            // Herramientas de audio: separacion de pistas y reduccion de ruido
            commands::audio_tools::get_audio_tools_info,
            commands::audio_tools::separate_audio,
            commands::audio_tools::denoise_audio,
            commands::audio_tools::cancel_audio_tool,
            // Tiempo real
            commands::realtime::realtime_start,
            commands::realtime::realtime_stop,
            commands::realtime::realtime_status,
            // Texto a voz
            commands::tts::get_tts_voices,
            commands::tts::tts_autosave,
            commands::tts::tts_generate,
            commands::tts::list_tts_items,
            commands::tts::delete_tts_item,
            // Grabaciones e historial
            commands::recordings::list_recordings,
            commands::recordings::rename_recording,
            commands::recordings::delete_recording,
            commands::recordings::list_activity_log,
            commands::recordings::clear_activity_log,
            // Administracion local y activacion offline
            commands::admin::get_activation_status,
            commands::admin::admin_setup,
            commands::admin::admin_login,
            commands::admin::admin_logout,
            commands::admin::admin_validate,
            commands::admin::admin_change_password,
            commands::admin::admin_activate,
            commands::admin::admin_deactivate,
            commands::admin::admin_processes,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Par2 RVC");
    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = app_handle.try_state::<Arc<AppState>>() {
                shutdown_background_work(&state);
            } else {
                crate::process::manager().shutdown_all();
            }
        }
    });
}
