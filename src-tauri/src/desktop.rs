use crate::{app::Runtime, db::*, notifications};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tauri::Manager;
type Shared = Arc<Mutex<Runtime>>;
#[tauri::command]
async fn action(
    state: tauri::State<'_, Shared>,
    kind: String,
    payload: Value,
) -> std::result::Result<Value, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if matches!(kind.as_str(), "telegram_link_check" | "telegram_test_send") {
            let prepared = shared.lock()
                .map_err(|_| "No se pudo acceder a los datos. Reinicia DoggyApp.".to_string())?
                .prepare_telegram_network(&kind, &payload).map_err(|error| error.to_string())?;
            let outcome = prepared.perform(&notifications::UreqTransport).map_err(|error| error.to_string())?;
            return shared.lock()
                .map_err(|_| "No se pudo acceder a los datos. Reinicia DoggyApp.".to_string())?
                .complete_telegram_network(prepared, outcome).map_err(|error| error.to_string());
        }
        let mut r = shared
            .lock()
            .map_err(|_| "No se pudo acceder a los datos. Reinicia DoggyApp.")?;
        let result = r.execute(&kind, payload);
        result.map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn print_report(
    window: tauri::WebviewWindow,
    state: tauri::State<'_, Shared>,
) -> std::result::Result<(), String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        shared
            .lock()
            .map_err(|_| "No se pudo acceder a los datos. Reinicia DoggyApp.".to_string())?
            .execute("print_report", json!({}))
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())??;

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    { window.print().map_err(|error| error.to_string()) }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    { let _ = window; Err("La impresión nativa aún no está verificada en este sistema".to_string()) }
}
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let root = app.path().app_local_data_dir()?;
            let store = Store::open(&root).map_err(|e| std::io::Error::other(e.to_string()))?;
            let runtime = Runtime::new(store);
            let notification_store = runtime.store.clone();
            let shared = Arc::new(Mutex::new(runtime));
            app.manage(shared.clone());
            std::thread::spawn(move || loop {
                let _ = notifications::process_due(&notification_store, &notifications::UreqTransport);
                std::thread::sleep(std::time::Duration::from_secs(60));
            });
            std::thread::spawn(move || loop {
                if let Ok(runtime) = shared.lock() {
                    let _ = runtime.store.automatic_backup();
                }
                std::thread::sleep(std::time::Duration::from_secs(60));
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![action, print_report])
        .run(tauri::generate_context!())
        .expect("No se pudo iniciar DoggyApp");
}
