use anyhow::{ensure, Context, Result};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

const STORE_KEY: &str = "storage_folders";
pub const HISTORY_DB: &str = "history.db";
pub const RECORDINGS: &str = "recordings";
pub const SILERO_WEIGHTS: &str = "silero-vad-v6.2-F32.gguf";
pub const AUDIO_CPP_WEIGHTS: &str = "gigaam-v4-rnnt-q8_0.gguf";
pub const GIGAAM_VAD_WEIGHTS: &str = "gigaam-v4-vad.gguf";
pub const HF_CACHE_DIR: &str = "huggingface-hub";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum StorageKind {
    Models,
    History,
}

#[derive(Clone, Copy, Deserialize, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StorageAction {
    UseFolder,
    Transfer,
    Cancel,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Folder {
    active: Option<PathBuf>,
    pending: Option<PathBuf>,
    open_existing: bool,
    action: Option<StorageAction>,
    error: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct StorageSettings {
    models: Folder,
    history: Folder,
    migrated: bool,
    first_run_complete: Option<bool>,
}

#[derive(Serialize, Type)]
pub struct StorageFolder {
    active: String,
    default: String,
    pending: Option<String>,
    error: Option<String>,
}

impl StorageSettings {
    fn folder(&mut self, kind: StorageKind) -> &mut Folder {
        match kind {
            StorageKind::Models => &mut self.models,
            StorageKind::History => &mut self.history,
        }
    }
}

fn read(app: &AppHandle) -> Result<StorageSettings> {
    crate::config_recovery::get(app, STORE_KEY)
        .map(serde_json::from_value)
        .transpose()
        .map(|value| value.unwrap_or_default())
        .context("Failed to read storage folders")
}

fn save(app: &AppHandle, settings: &StorageSettings) -> Result<()> {
    crate::config_recovery::set(app, STORE_KEY, serde_json::to_value(settings)?)
}

pub fn validate_config(value: Option<&serde_json::Value>) -> Result<()> {
    if let Some(value) = value {
        let settings: StorageSettings = serde_json::from_value(value.clone()).context("Invalid field storage_folders")?;
        for (name, folder) in [("models", settings.models), ("history", settings.history)] {
            for (field, path) in [("active", folder.active), ("pending", folder.pending)] {
                ensure!(path.is_none_or(|path| path.is_absolute()),"Invalid path storage_folders.{name}.{field}");
            }
        }
    }
    Ok(())
}

pub fn clear_backup_pending(values: &mut serde_json::Map<String, serde_json::Value>) {
    if let Some(root) = values.get_mut(STORE_KEY).and_then(serde_json::Value::as_object_mut) {
        for kind in ["models","history"] {
            if let Some(folder) = root.get_mut(kind).and_then(serde_json::Value::as_object_mut) {
                for key in ["pending","action","open_existing","error"] {
                    folder.remove(key);
                }
            }
        }
    }
}

pub fn config_history_path(app: &AppHandle, values: &serde_json::Map<String, serde_json::Value>) -> Result<PathBuf> {
    if let Some(path) = values.get(STORE_KEY).and_then(|v| v.pointer("/history/active")).and_then(serde_json::Value::as_str) {
        return Ok(PathBuf::from(path));
    }
    default_path(app,StorageKind::History)
}

pub fn check_recovery_history(path: &Path) -> Result<()> {
    ensure!(path.is_absolute() && existing_history(path)?, "Select a folder with an existing Dictée history");
    Ok(())
}

pub fn factory_recovery_config(path: &Path) -> Result<serde_json::Map<String,serde_json::Value>> {
    let mut settings = crate::settings::get_default_settings();
    settings.onboarding_completed = true;
    let mut folders = StorageSettings::default();
    folders.history.active = Some(path.into());
    folders.migrated = true;
    folders.first_run_complete = Some(true);
    Ok(serde_json::Map::from_iter([
        ("settings".into(),serde_json::to_value(settings)?),
        (STORE_KEY.into(),serde_json::to_value(folders)?),
    ]))
}

pub fn data_root(app: &AppHandle) -> Result<PathBuf> {
    if let Some(root) = crate::portable::data_dir() {
        return Ok(root.clone());
    }
    #[cfg(windows)]
    return Ok(app.path().local_data_dir()?.join("Dictée"));
    #[cfg(not(windows))]
    Ok(app.path().app_data_dir()?)
}

pub fn settings_path(app: &AppHandle) -> Result<PathBuf> {
    Ok(data_root(app)?.join(crate::settings::SETTINGS_STORE_PATH))
}

pub fn logs_path(app: &AppHandle) -> Result<PathBuf> {
    Ok(data_root(app)?.join("logs"))
}

pub fn webview_path(app: &AppHandle) -> Result<Option<PathBuf>> {
    if let Some(root) = crate::portable::data_dir() {
        return Ok(Some(root.join("webview")));
    }
    #[cfg(windows)]
    return Ok(Some(data_root(app)?.join("cache").join("webview")));
    #[cfg(not(windows))]
    Ok(None)
}

pub fn documents_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .document_dir()
        .ok()
        .map(|path| path.join("Dictée"))
}

pub fn audio_cpp_dir() -> io::Result<PathBuf> {
    std::env::current_exe().map(|exe| exe.with_file_name("audio-cpp"))
}

fn default_path(app: &AppHandle, kind: StorageKind) -> Result<PathBuf> {
    Ok(data_root(app)?.join(match kind {
        StorageKind::Models => "models",
        StorageKind::History => "history",
    }))
}

pub fn active_path(app: &AppHandle, kind: StorageKind) -> Result<PathBuf> {
    let settings = read(app)?;
    let folder = match kind {
        StorageKind::Models => settings.models,
        StorageKind::History => settings.history,
    };
    match folder.active {
        Some(path) => Ok(path),
        None => default_path(app, kind),
    }
}

pub fn history_is_custom(app: &AppHandle) -> Result<bool> {
    Ok(read(app)?.history.active.is_some())
}

pub fn audio_cpp_weights(app: &AppHandle, filename: &str) -> Result<PathBuf> {
    Ok(active_path(app, StorageKind::Models)?.join(filename))
}

pub fn copy_bundled_weights(app: &AppHandle, models: &Path) -> Result<()> {
    let bundle = audio_cpp_dir()?;
    for filename in [AUDIO_CPP_WEIGHTS, GIGAAM_VAD_WEIGHTS, SILERO_WEIGHTS] {
        let source = if filename == SILERO_WEIGHTS {
            app.path().resolve(
                format!("resources/models/{filename}"),
                tauri::path::BaseDirectory::Resource,
            )?
        } else {
            bundle.join(filename)
        };
        let target = models.join(filename);
        if source.is_file() && !target.exists() {
            copy_file(&source, &target)?;
        }
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn open_storage_folder(app: AppHandle, kind: StorageKind) -> Result<(), String> {
    let path = active_path(&app, kind).map_err(|error| error.to_string())?;
    app.opener()
        .open_path(path.to_string_lossy().into_owned(), None::<String>)
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn inspect_history_folder(app: AppHandle, path: Option<String>) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<bool> {
        let target = path
            .map(PathBuf::from)
            .unwrap_or(default_path(&app, StorageKind::History)?);
        ensure!(
            target.is_absolute(),
            "Choose a folder using an absolute path"
        );
        existing_history(&target)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| format!("{error:#}"))
}

#[tauri::command]
#[specta::specta]
pub fn get_storage_folder(app: AppHandle, kind: StorageKind) -> Result<StorageFolder, String> {
    let mut settings = read(&app).map_err(|err| err.to_string())?;
    let folder = settings.folder(kind);
    let default = default_path(&app, kind).map_err(|err| err.to_string())?;
    let display = |path: &Path| path.to_string_lossy().into_owned();
    Ok(StorageFolder {
        active: display(folder.active.as_deref().unwrap_or(&default)),
        default: display(&default),
        pending: folder.pending.as_deref().map(display),
        error: folder.error.clone(),
    })
}

fn check_target(app: &AppHandle, kind: StorageKind, current: &Path, target: &Path) -> Result<()> {
    ensure!(
        target.is_absolute() && target.is_dir(),
        "Choose an existing folder"
    );
    if !same_folder(target, current) {
        validate_target(app, kind, current, target)?;
    }
    tempfile::tempfile_in(target).context("Cannot write to the selected folder")?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn set_storage_folder(
    app: AppHandle,
    kind: StorageKind,
    path: Option<String>,
    action: StorageAction,
    open_existing: bool,
) -> Result<StorageFolder, String> {
    let schedule = || -> Result<()> {
        let mut settings = read(&app)?;
        let folder = settings.folder(kind);
        if action == StorageAction::Cancel {
            folder.pending = None;
            folder.action = None;
            folder.open_existing = false;
            folder.error = None;
            return save(&app, &settings);
        }
        let default = default_path(&app, kind)?;
        let current = folder.active.as_deref().unwrap_or(&default);
        let target = if let Some(path) = path {
            PathBuf::from(path)
        } else {
            fs::create_dir_all(&default)?;
            default.clone()
        };
        ensure!(
            target != current && !same_folder(&target, current),
            "This folder is already in use"
        );
        check_target(&app, kind, current, &target)?;
        if matches!(kind, StorageKind::History) {
            validate_history_action(&target, action, open_existing)?;
        }
        folder.pending = Some(target);
        folder.action = Some(action);
        folder.open_existing = open_existing;
        folder.error = None;
        save(&app, &settings)
    };
    schedule().map_err(|err| format!("{err:#}"))?;
    get_storage_folder(app, kind)
}

fn validate_history_action(root: &Path, action: StorageAction, open_existing: bool) -> Result<()> {
    if action == StorageAction::Transfer {
        ensure!(matches!(root.join(HISTORY_DB).symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound),
            "There is already a history database in the destination. Use the existing folder or select another destination.");
    } else {
        ensure!(
            existing_history(root)? == open_existing,
            "Confirm the selected history again"
        );
    }
    Ok(())
}

fn create_empty_history(root: &Path) -> Result<()> {
    let db = root.join(HISTORY_DB);
    let staging = tempfile::tempdir_in(root)?;
    let new_db = staging.path().join(HISTORY_DB);
    crate::managers::history::HistoryManager::initialize_database(&new_db)?;
    fs::create_dir_all(root.join(RECORDINGS))?;
    copy_file(&new_db, &db)
}

pub fn initialize_first_run_state(app: &AppHandle) -> Result<bool> {
    let mut settings = read(app)?;
    if let Some(complete) = settings.first_run_complete {
        return Ok(!complete);
    }
    let legacy = crate::portable::app_data_dir(app)?;
    let existing_profile = settings.migrated
        || settings.models.active.is_some()
        || settings.history.active.is_some()
        || legacy.join(HISTORY_DB).is_file()
        || default_path(app, StorageKind::History)?
            .join(HISTORY_DB)
            .is_file()
        || crate::config_recovery::get(app, "settings")
            .and_then(|value| {
                value
                    .get("onboarding_completed")
                    .and_then(serde_json::Value::as_bool)
            })
            .unwrap_or(false);
    settings.first_run_complete = Some(existing_profile);
    save(app, &settings)?;
    Ok(!existing_profile)
}

#[tauri::command]
#[specta::specta]
pub fn needs_storage_setup(app: AppHandle) -> Result<bool, String> {
    read(&app)
        .map(|settings| crate::config_recovery::recovery(&app).is_none() && settings.first_run_complete == Some(false))
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn finish_storage_setup(
    app: AppHandle,
    models: Option<String>,
    history: Option<String>,
    open_existing: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<()> {
        let mut settings = read(&app)?;
        ensure!(
            settings.first_run_complete == Some(false),
            "Storage setup has already completed"
        );
        let models = models.map(PathBuf::from);
        let history = history.map(PathBuf::from);
        for (kind, path) in [
            (StorageKind::Models, &models),
            (StorageKind::History, &history),
        ] {
            if let Some(path) = path {
                check_target(&app, kind, &default_path(&app, kind)?, path)?;
            }
        }
        if let (Some(models), Some(history)) = (&models, &history) {
            let models = fs::canonicalize(models)?;
            let history = fs::canonicalize(history)?;
            ensure!(
                !models.starts_with(&history) && !history.starts_with(&models),
                "Choose separate folders for models and history"
            );
        }
        if let Some(root) = &history {
            validate_history_action(root, StorageAction::UseFolder, open_existing)?;
            if !open_existing {
                create_empty_history(root)?;
            }
        }
        settings.models.active = models;
        settings.history.active = history;
        settings.first_run_complete = Some(true);
        save(&app, &settings)?;
        app.request_restart();
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| format!("{error:#}"))
}

#[derive(Serialize, Type)]
pub struct StorageLocation {
    key: String,
    path: String,
    available: bool,
}

fn locations(app: &AppHandle) -> Result<Vec<(&'static str, PathBuf)>> {
    let exe = std::env::current_exe()?;
    let history = active_path(app, StorageKind::History)?;
    let models = active_path(app, StorageKind::Models)?;
    let cache = webview_path(app)?
        .map(|path| {
            if crate::portable::is_portable() {
                path
            } else {
                path.parent().unwrap_or(&path).to_path_buf()
            }
        })
        .unwrap_or(app.path().app_cache_dir()?);
    let mut paths = vec![
        ("application", exe),
        ("resources", app.path().resource_dir()?.join("resources")),
        ("engineFiles", audio_cpp_dir()?),
        ("dataRoot", data_root(app)?),
        ("configuration", settings_path(app)?),
        ("database", history.join(HISTORY_DB)),
        ("recordings", history.join(RECORDINGS)),
        ("cache", cache),
        ("logs", logs_path(app)?),
        ("modelDownloads", models.join(HF_CACHE_DIR)),
    ];
    paths.extend(
        crate::managers::model::hf_caches()
            .into_iter()
            .map(|cache| ("sharedModels", cache.path().clone())),
    );
    if let Some(exports) = documents_path(app) {
        paths.push(("exports", exports));
    }
    Ok(paths)
}

#[tauri::command]
#[specta::specta]
pub fn get_storage_locations(app: AppHandle) -> Result<Vec<StorageLocation>, String> {
    locations(&app)
        .map(|paths| {
            paths
                .into_iter()
                .map(|(key, path)| StorageLocation {
                    key: key.into(),
                    available: path.exists(),
                    path: path.to_string_lossy().into_owned(),
                })
                .collect()
        })
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn open_storage_location(app: AppHandle, key: String, path: String) -> Result<(), String> {
    let paths = locations(&app).map_err(|error| error.to_string())?;
    let (_, location) = paths
        .into_iter()
        .find(|(label, candidate)| {
            *label == key.as_str() && candidate.to_string_lossy() == path.as_str()
        })
        .ok_or_else(|| "This storage location has changed".to_owned())?;
    if location.is_file() {
        app.opener().reveal_item_in_dir(location)
    } else {
        app.opener()
            .open_path(location.to_string_lossy().into_owned(), None::<String>)
    }
    .map_err(|error| error.to_string())
}

fn same_folder(left: &Path, right: &Path) -> bool {
    fs::canonicalize(left)
        .ok()
        .zip(fs::canonicalize(right).ok())
        .is_some_and(|(left, right)| left == right)
}

fn validate_target(app: &AppHandle, kind: StorageKind, source: &Path, target: &Path) -> Result<()> {
    let other = match kind {
        StorageKind::Models => StorageKind::History,
        StorageKind::History => StorageKind::Models,
    };
    let other_folder = active_path(app, other)?;
    let other_default = default_path(app, other)?;
    let model_bundle = audio_cpp_dir()?;
    let data = fs::canonicalize(data_root(app)?)?;
    let target = fs::canonicalize(target)?;
    ensure!(
        !data.starts_with(&target),
        "Choose a subfolder or a separate storage folder"
    );
    for protected in [
        source,
        &other_folder,
        &other_default,
        &model_bundle,
        &data.join("logs"),
        &data.join("cache"),
        &data.join("webview"),
    ] {
        if let Ok(protected) = fs::canonicalize(protected) {
            ensure!(
                !target.starts_with(&protected) && !protected.starts_with(&target),
                "Choose a separate folder for this type of storage"
            );
        }
    }
    Ok(())
}

/// Preserve the old profile until both the history and settings have been migrated.
pub fn migrate_legacy(app: &AppHandle, desktop: bool) -> Result<()> {
    let mut settings = read(app)?;
    if settings.migrated {
        return Ok(());
    }
    let legacy = crate::portable::app_data_dir(app)?;
    let root = data_root(app)?;

    let models = active_path(app, StorageKind::Models)?;
    let legacy_models = app.path().data_dir()?.join("com.pais.handy").join("models");
    if settings.models.active.is_none() && legacy_models.is_dir() {
        fs::create_dir_all(&models)?;
        if !same_folder(&legacy_models, &models) {
            copy_models(&legacy_models, &models)?;
        }
    }
    if !desktop {
        return Ok(());
    }

    for file in ["custom_start.wav", "custom_stop.wav", "hooks/transcription"] {
        let source = legacy.join(file);
        let target = root.join(file);
        if source.is_file() && !target.exists() {
            fs::create_dir_all(target.parent().context("Missing data directory")?)?;
            copy_file(&source, &target)?;
            fs::set_permissions(&target, fs::metadata(source)?.permissions())?;
        }
    }

    let history = default_path(app, StorageKind::History)?;
    let old_db = legacy.join(HISTORY_DB);
    if settings.history.active.is_none() && old_db.is_file() && !history.join(HISTORY_DB).exists() {
        let old_audio = crate::config_recovery::get(app, STORE_KEY)
            .and_then(|value| {
                value
                    .pointer("/recordings/active")
                    .and_then(|p| p.as_str())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(|| legacy.join(RECORDINGS));
        migrate_history(&old_db, &old_audio, &history)?;
    }
    settings.migrated = true;
    save(app, &settings)
}

/// Apply scheduled changes before opening the desktop's history or models.
pub fn apply_pending(app: &AppHandle) -> Result<()> {
    let mut settings = read(app)?;
    for kind in [StorageKind::Models, StorageKind::History] {
        let default = default_path(app, kind)?;
        let folder = settings.folder(kind);
        let Some(target) = folder.pending.take() else {
            continue;
        };
        let source = folder.active.as_deref().unwrap_or(&default);
        let action = folder.action.take().unwrap_or(if folder.open_existing {
            StorageAction::UseFolder
        } else {
            StorageAction::Transfer
        });
        let result = check_target(app, kind, source, &target).and_then(|()| match (kind, action) {
            (StorageKind::Models, StorageAction::UseFolder) => Ok(()),
            (StorageKind::Models, StorageAction::Transfer) => copy_models(source, &target),
            (StorageKind::History, action) => {
                validate_history_action(&target, action, folder.open_existing)?;
                match action {
                    StorageAction::UseFolder if folder.open_existing => Ok(()),
                    StorageAction::UseFolder => create_empty_history(&target),
                    StorageAction::Transfer => {
                        migrate_history(&source.join(HISTORY_DB), &source.join(RECORDINGS), &target)
                    }
                    StorageAction::Cancel => Ok(()),
                }
            }
            (_, StorageAction::Cancel) => Ok(()),
        });
        folder.open_existing = false;
        match result {
            Ok(()) => {
                folder.active = (!same_folder(&target, &default)).then_some(target);
                folder.error = None;
            }
            Err(error) => {
                log::error!("Could not change {kind:?} folder: {error:#}");
                folder.error = Some(format!("{error:#}"));
            }
        }
        save(app, &settings)?;
    }
    Ok(())
}

fn open_history(path: &Path) -> Result<Connection> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("Cannot open history {}", path.display()))?;
    let check: String = connection.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    ensure!(
        check == "ok",
        "History failed SQLite integrity check: {check}"
    );
    connection.prepare(
        "SELECT id, file_name, timestamp, saved, title, transcription_text FROM transcription_history LIMIT 0",
    )?;
    Ok(connection)
}

fn existing_history(root: &Path) -> Result<bool> {
    let db = root.join(HISTORY_DB);
    match db.symlink_metadata() {
        Ok(metadata) => {
            ensure!(
                metadata.is_file() && root.join(RECORDINGS).is_dir(),
                "The selected history needs both history.db and recordings"
            );
            open_history(&db)?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn migrate_history(db: &Path, recordings: &Path, target: &Path) -> Result<()> {
    let dest_db = target.join(HISTORY_DB);
    ensure!(
        matches!(dest_db.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound),
        "A history database already exists at {}",
        dest_db.display()
    );

    let connection = open_history(db)?;
    fs::create_dir_all(target)?;
    let staging = tempfile::tempdir_in(target)?;
    let snapshot = staging.path().join(HISTORY_DB);
    let snapshot_path = snapshot
        .to_str()
        .context("History path is not valid UTF-8")?;
    connection.execute("VACUUM INTO ?1", [snapshot_path])?;
    let checked = open_history(&snapshot)?;

    let destination = target.join(RECORDINGS);
    fs::create_dir_all(&destination)?;
    ensure!(
        fs::symlink_metadata(&destination)?.is_dir(),
        "The target recordings must be a directory"
    );
    let mut statement = checked.prepare("SELECT DISTINCT file_name FROM transcription_history")?;
    let filenames = statement.query_map([], |row| row.get::<_, String>(0))?;
    let available = recordings.try_exists()?;
    let mut missing = 0;
    for file in filenames {
        let file = file?;
        if file.is_empty() {
            continue;
        }
        let relative = Path::new(&file);
        ensure!(
            matches!(
                relative.components().next(),
                Some(std::path::Component::Normal(_))
            ) && relative.components().count() == 1,
            "Invalid recording name in history"
        );
        let source = recordings.join(relative);
        match source.metadata() {
            Ok(metadata) if metadata.is_file() => copy_file(&source, &destination.join(relative))?,
            Ok(_) => missing += 1,
            Err(error) if error.kind() == io::ErrorKind::NotFound => missing += 1,
            Err(error) => {
                return Err(error).with_context(|| format!("Cannot read {}", source.display()))
            }
        }
    }
    ensure!(
        available || missing == 0,
        "The original recordings folder is unavailable"
    );
    if missing > 0 {
        log::warn!("History already has {missing} entries with missing recordings");
    }
    if available {
        for entry in fs::read_dir(recordings)? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
                && !destination.join(entry.file_name()).exists()
            {
                copy_file(&entry.path(), &destination.join(entry.file_name()))?;
            }
        }
    }
    // Publish the database last. A retry can reuse identical audio already copied.
    copy_file(&snapshot, &dest_db)
}

fn copy_models(source: &Path, target: &Path) -> Result<()> {
    ensure!(target.is_dir(), "The selected folder is unavailable");
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let path = entry.path();
        let destination = target.join(&name);
        if name == HF_CACHE_DIR && entry.file_type()?.is_dir() {
            copy_cache(&path, &destination)?;
        } else if path.is_file()
            && matches!(
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref(),
                Some("gguf" | "bin" | "onnx" | "partial")
            )
        {
            copy_file(&path, &destination)?;
        }
    }
    Ok(())
}

fn copy_cache(source: &Path, target: &Path) -> Result<()> {
    match fs::create_dir(target) {
        Ok(()) => {}
        Err(error)
            if error.kind() == io::ErrorKind::AlreadyExists
                && fs::symlink_metadata(target)?.file_type().is_dir() => {}
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot create {}", target.display()))
        }
    }

    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let dest = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_cache(&entry.path(), &dest)?;
        } else if entry.path().is_file() {
            copy_file(&entry.path(), &dest)?;
        }
    }
    Ok(())
}

fn copy_file(source: &Path, target: &Path) -> Result<()> {
    if target.symlink_metadata().is_ok() {
        ensure!(
            target.symlink_metadata()?.file_type().is_file() && same_contents(source, target)?,
            "A different file already exists at {}",
            target.display()
        );
        return Ok(());
    }
    let parent = target
        .parent()
        .context("The destination has no parent folder")?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut File::open(source)?, &mut temporary)?;
    temporary.as_file().sync_all()?;
    temporary
        .persist_noclobber(target)
        .with_context(|| format!("Cannot copy to {}", target.display()))?;
    Ok(())
}

fn same_contents(first: &Path, second: &Path) -> io::Result<bool> {
    let first = File::open(first)?;
    let second = File::open(second)?;
    if first.metadata()?.len() != second.metadata()?.len() {
        return Ok(false);
    }
    let mut first = BufReader::new(first);
    let mut second = BufReader::new(second);
    loop {
        let a = first.fill_buf()?;
        let b = second.fill_buf()?;
        let len = a.len().min(b.len());
        if len == 0 {
            return Ok(a.is_empty() && b.is_empty());
        }
        if a[..len] != b[..len] {
            return Ok(false);
        }
        first.consume(len);
        second.consume(len);
    }
}
