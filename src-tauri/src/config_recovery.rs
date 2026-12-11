use anyhow::{ensure, Context, Result};
use serde_json::{Map, Value};
use std::{fs, io::{ErrorKind, Write}, path::{Path,PathBuf}, sync::{Mutex, atomic::{AtomicBool, Ordering}}};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

#[derive(Clone, serde::Serialize, specta::Type)]
pub struct ConfigRecovery {
    mode: String,
    path: String,
    reason: String,
    backup_error: Option<String>,
    history: Option<String>,
}

pub struct ConfigStore {
    values: Mutex<Map<String, Value>>,
    recovery: Option<ConfigRecovery>,
    backup_ready: AtomicBool,
    retention_ready: AtomicBool,
}

fn backup_path(app: &AppHandle) -> Result<PathBuf> {
    Ok(crate::storage::data_root(app)?.join("backup").join("settings_store.json.bak"))
}

fn fallback_request(app: &AppHandle) -> Result<PathBuf> {
    Ok(crate::storage::data_root(app)?.join("recovery-once.json"))
}

fn load(path: &Path) -> Result<Option<Map<String, Value>>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let parsed = serde_json::from_slice::<Map<String, Value>>(&bytes)
        .map_err(|error| anyhow::anyhow!("JSON: line {}, column {} ({:?})",error.line(),error.column(),error.classify()))?;
    let settings = parsed.get("settings").and_then(Value::as_object).context("Expected a settings object")?;
    if serde_json::from_value::<crate::settings::AppSettings>(Value::Object(settings.clone())).is_err() {
        let defaults = serde_json::to_value(crate::settings::get_default_settings())?;
        for (key,value) in settings {
            let mut candidate = defaults.clone();
            candidate[key] = value.clone();
            ensure!(serde_json::from_value::<crate::settings::AppSettings>(candidate).is_ok(),
                "Invalid field settings.{key}");
        }
        anyhow::bail!("Invalid settings object");
    }
    crate::storage::validate_config(parsed.get("storage_folders"))?;
    Ok(Some(parsed))
}

pub fn initialize(app: &AppHandle) -> Result<()> {
    let path = crate::storage::settings_path(app)?;
    let reserve_path = backup_path(app)?;
    let legacy = crate::portable::app_data_dir(app)?.join(crate::settings::SETTINGS_STORE_PATH);
    let root = crate::storage::data_root(app)?;
    let former_profile = reserve_path.try_exists()? || root.join("history").join("history.db").exists();
    let primary = match load(&path) {
        Ok(None) if !former_profile && legacy != path => load(&legacy),
        result => result,
    };
    let mut recovery = None;
    let mut values = match primary {
        Ok(Some(values)) => values,
        Ok(None) if !former_profile && !crate::portable::app_data_dir(app)?.join("history.db").exists() => Map::new(),
        failure => {
            let reason = failure.err().map(|e| format!("{e:#}")).unwrap_or_else(|| "Settings file is missing".into());
            let backup = load(&reserve_path).and_then(|backup| backup.context("Backup is missing"));
            let (mode, values, backup_error, history) = match backup {
                Ok(values) => {
                    let history = crate::storage::config_history_path(app,&values)?;
                    ("backup",values,None,Some(history.to_string_lossy().into_owned()))
                }
                Err(error) => {
                    let request = fallback_request(app)?;
                    let requested = fs::read_to_string(&request).ok();
                    if requested.is_some() { fs::remove_file(&request)?; }
                    let target = requested.and_then(|text| serde_json::from_str::<PathBuf>(&text).ok());
                    match target.filter(|path| crate::storage::check_recovery_history(path).is_ok()) {
                        Some(history) => {
                            let values = crate::storage::factory_recovery_config(&history)?;
                            ("factory",values,Some(error.to_string()),Some(history.to_string_lossy().into_owned()))
                        }
                        None => ("blocked",Map::new(),Some(error.to_string()),None),
                    }
                }
            };
            log::warn!("Settings {}: {}. Recovery mode: {}",path.display(),reason,mode);
            recovery = Some(ConfigRecovery{mode:mode.into(),path:path.to_string_lossy().into_owned(), reason,backup_error,history});
            values
        }
    };
    let explicit_retention = values.get("settings").is_some_and(|v| match v.get("recording_retention_period").and_then(Value::as_str) {
        Some("preserve_limit") => v.get("history_limit").and_then(Value::as_u64).is_some(),
        Some("days3"|"weeks2"|"months3"|"never") => true,
        _ => false,
    });
    if !explicit_retention {
        if let Some(settings) = values.get_mut("settings").and_then(Value::as_object_mut) {
            settings.insert("recording_retention_period".into(),Value::String("never".into()));
        }
    }
    app.manage(ConfigStore{values:Mutex::new(values),recovery,backup_ready:AtomicBool::new(false),retention_ready:AtomicBool::new(explicit_retention)});
    Ok(())
}

pub fn recovery(app: &AppHandle) -> Option<ConfigRecovery> {
    app.state::<ConfigStore>().recovery.clone()
}

pub fn blocked(app: &AppHandle) -> bool {
    recovery(app).is_some_and(|view| view.mode == "blocked")
}

pub fn retention_allowed(app: &AppHandle) -> bool {
    app.try_state::<ConfigStore>().is_some_and(|state| state.recovery.is_none() && state.retention_ready.load(Ordering::Acquire))
}

pub fn enable_retention(app: &AppHandle) {
    app.state::<ConfigStore>().retention_ready.store(true,Ordering::Release);
}

pub fn get(app: &AppHandle,key: &str) -> Option<Value> {
    app.state::<ConfigStore>().values.lock().unwrap().get(key).cloned()
}

fn atomic_write(path: &Path,value: &impl serde::Serialize) -> Result<()> {
    let parent = path.parent().context("Missing configuration directory")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut temp,value)?;
    temp.write_all(b"\n")?;
    temp.as_file().sync_all()?;
    temp.persist(path).with_context(|| format!("Could not replace {}",path.display()))?;
    Ok(())
}

fn save_backup(app: &AppHandle,values: &Map<String, Value>) {
    let result = (|| -> Result<()> {
        let mut safe = values.clone();
        crate::storage::clear_backup_pending(&mut safe);
        atomic_write(&backup_path(app)?,&safe)
    })();
    if let Err(error) = result { log::error!("Could not update settings backup: {error:#}"); }
}

pub fn set(app: &AppHandle,key: &str,value: Value) -> Result<()> {
    let state = app.state::<ConfigStore>();
    let mut values = state.values.lock().unwrap();
    if state.recovery.is_some() {
        values.insert(key.into(),value);
        return Ok(());
    }
    if key != "settings" && !values.contains_key("settings") {
        values.insert("settings".into(), serde_json::to_value(crate::settings::get_default_settings())?);
    }
    let previous = values.insert(key.into(),value);
    if let Err(error) = atomic_write(&crate::storage::settings_path(app)?,&*values) {
        if let Some(previous) = previous { values.insert(key.into(),previous); } else { values.remove(key); }
        return Err(error);
    }
    if state.backup_ready.load(Ordering::Acquire) { save_backup(app,&values); }
    Ok(())
}

pub fn checkpoint(app: &AppHandle) {
    let state = app.state::<ConfigStore>();
    if state.recovery.is_none() {
        let values = state.values.lock().unwrap();
        let history_available = crate::storage::config_history_path(app, &values)
            .and_then(|path| crate::storage::check_recovery_history(&path))
            .is_ok();
        if values.contains_key("settings") && history_available {
            save_backup(app,&values);
            state.backup_ready.store(true,Ordering::Release);
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn config_recovery_status(app: AppHandle) -> Option<ConfigRecovery> { recovery(&app) }

#[tauri::command]
#[specta::specta]
pub fn open_recovery_config(app: AppHandle) -> Result<(), String> {
    let path = crate::storage::settings_path(&app).map_err(|e| e.to_string())?;
    let open = if path.is_file() { path } else { path.parent().ok_or("Missing settings directory")?.to_path_buf() };
    app.opener().open_path(open.to_string_lossy().into_owned(),None::<String>).map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn restart_after_config_edit(app: AppHandle) { app.request_restart(); }

#[tauri::command]
#[specta::specta]
pub fn start_factory_recovery(app: AppHandle, history: String) -> Result<(), String> {
    (|| -> Result<()> {
        ensure!(blocked(&app),"Factory recovery is available when neither config can be loaded");
        let history = PathBuf::from(history);
        crate::storage::check_recovery_history(&history)?;
        atomic_write(&fallback_request(&app)?,&history)?;
        app.request_restart();
        Ok(())
    })().map_err(|e| format!("{e:#}"))
}
