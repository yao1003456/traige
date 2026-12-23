use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use tauri::Manager;

use crate::analysis::AiProvider;
use crate::catalog::CatalogRepository;
use crate::commands;
use crate::error::TriageError;
use crate::ingest::heic::{HeicDecoder, WindowsWicHeicDecoder};

#[derive(Clone)]
pub struct AppState {
    pub repo: Arc<CatalogRepository>,
    pub cache_root: PathBuf,
    pub heic_decoder: Arc<dyn HeicDecoder>,
    pub ai_provider: Arc<RwLock<Arc<dyn AiProvider>>>,
    pub ai_culling_active: Arc<AtomicBool>,
    pub ai_culling_cancel: Arc<AtomicBool>,
}

impl AppState {
    pub fn new(
        repo: CatalogRepository,
        cache_root: PathBuf,
        heic_decoder: Arc<dyn HeicDecoder>,
    ) -> Self {
        let provider = commands::build_ai_provider_from_repo(&repo);
        Self {
            repo: Arc::new(repo),
            cache_root,
            heic_decoder,
            ai_provider: Arc::new(RwLock::new(provider)),
            ai_culling_active: Arc::new(AtomicBool::new(false)),
            ai_culling_cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn request_cancel_ai_culling(&self) -> bool {
        self.ai_culling_cancel.store(true, Ordering::SeqCst);
        self.ai_culling_active.load(Ordering::SeqCst)
    }

    pub fn with_ai_provider(self, provider: Arc<dyn AiProvider>) -> Self {
        if let Ok(mut guard) = self.ai_provider.write() {
            *guard = provider;
        }
        self
    }

    pub fn current_ai_provider(&self) -> Result<Arc<dyn AiProvider>, TriageError> {
        self.ai_provider
            .read()
            .map(|guard| Arc::clone(&*guard))
            .map_err(|_| TriageError::Internal("AI provider lock poisoned".to_string()))
    }

    pub fn reload_ai_provider(&self) -> Result<(), TriageError> {
        let provider = commands::build_ai_provider_from_repo(&self.repo);
        let mut guard = self
            .ai_provider
            .write()
            .map_err(|_| TriageError::Internal("AI provider lock poisoned".to_string()))?;
        *guard = provider;
        Ok(())
    }

    pub fn with_default_decoders(
        db_path: &Path,
        cache_root: PathBuf,
    ) -> Result<Self, TriageError> {
        fs::create_dir_all(&cache_root)?;
        let repo = CatalogRepository::open(db_path)?;
        let heic_decoder: Arc<dyn HeicDecoder> = Arc::new(WindowsWicHeicDecoder);
        Ok(Self::new(repo, cache_root, heic_decoder))
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_local_data_dir()?;
            fs::create_dir_all(&data_dir)?;
            let db_path = data_dir.join("triage.db");
            let cache_root = data_dir.join("cache");
            let state = AppState::with_default_decoders(&db_path, cache_root)?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::import_folder,
            commands::get_catalog,
            commands::update_culling,
            commands::export_xmp,
            commands::pick_folder_dialog,
            commands::get_ai_settings,
            commands::save_ai_settings,
            commands::run_ai_culling,
            commands::cancel_ai_culling,
            commands::get_ai_usage,
            commands::reset_ai_usage,
            commands::apply_ai_suggestions,
            commands::save_edit_recipe,
            commands::reset_edit_recipe,
            commands::propose_moods,
            commands::sync_look,
            commands::export_cube_lut,
            commands::export_tiff16,
            commands::batch_export_jpeg
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
