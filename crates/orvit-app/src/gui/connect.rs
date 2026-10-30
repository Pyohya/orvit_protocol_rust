//! 설정의 "AI 에이전트 연결", "업데이트" 화면이 부르는 명령.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, State};

use super::{AppState, Res};
use crate::agents::{self, ClientDto};
use crate::api::ApiServer;
use crate::cli_path::{self, PathStatus};
use crate::update::{UpdateStatus, Updater};

/// setup에서 부른다. 자동 확인이 끝날 때마다 `update` 이벤트를 보낸다.
pub fn start(app: &AppHandle) {
    let state = app.state::<AppState>();
    let updater = Updater::new(&state.paths.data, &state.paths.settings);
    let handle = app.clone();
    updater.spawn(move |s| {
        let _ = handle.emit("update", s);
    });
    app.manage(updater);
}

#[tauri::command]
pub fn update_status(u: State<'_, Arc<Updater>>) -> UpdateStatus {
    u.status()
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> UpdateStatus {
    let u = app.state::<Arc<Updater>>().inner().clone();
    let s = tauri::async_runtime::spawn_blocking(move || u.check()).await.unwrap_or_else(|_| app.state::<Arc<Updater>>().status());
    let _ = app.emit("update", s.clone());
    s
}

#[tauri::command]
pub fn update_skip(app: AppHandle, version: Option<String>) -> UpdateStatus {
    let s = app.state::<Arc<Updater>>().skip(version);
    let _ = app.emit("update", s.clone());
    s
}

#[tauri::command]
pub fn api_token(api: State<'_, ApiServer>) -> Option<String> {
    api.token()
}

#[tauri::command]
pub fn api_token_rotate(api: State<'_, ApiServer>) -> Res<String> {
    api.rotate_token()
}

#[tauri::command]
pub fn agents_list(s: State<'_, AppState>) -> Vec<ClientDto> {
    agents::list(&s.paths)
}

#[tauri::command]
pub async fn agent_connect(app: AppHandle, id: String) -> Res<ClientDto> {
    let paths = app.state::<AppState>().paths.clone();
    tauri::async_runtime::spawn_blocking(move || agents::connect(&id, &paths)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn agent_disconnect(app: AppHandle, id: String) -> Res<ClientDto> {
    let paths = app.state::<AppState>().paths.clone();
    tauri::async_runtime::spawn_blocking(move || agents::disconnect(&id, &paths)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cli_path_status() -> PathStatus {
    cli_path::status()
}

#[tauri::command]
pub fn cli_path_set(on: bool) -> Res<PathStatus> {
    if on { cli_path::install() } else { cli_path::uninstall() }
}
