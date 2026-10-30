//! GUI에서 로컬 API가 닿는 곳. AppState를 그대로 쓰고, API가 바꾼 건 `remote` 이벤트로 UI에 알린다.

use std::path::PathBuf;
use std::sync::Arc;

use orvit_core::config::{self, Settings};
use orvit_core::logbuf::LogBuffer;
use parking_lot::MutexGuard;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

use super::AppState;
use crate::api::{self, ApiServer, ApiStatus, Change, Host};
use crate::paths::AppPaths;
use crate::runtime::Runtime;

struct GuiHost {
    app: AppHandle,
    paths: AppPaths,
    logs: LogBuffer,
}

impl GuiHost {
    fn state(&self) -> &AppState {
        self.app.state::<AppState>().inner()
    }
}

impl Host for GuiHost {
    fn paths(&self) -> &AppPaths {
        &self.paths
    }

    fn logs(&self) -> &LogBuffer {
        &self.logs
    }

    fn mode(&self) -> &'static str {
        "gui"
    }

    fn runtime(&self) -> MutexGuard<'_, Option<Runtime>> {
        self.state().rt.lock()
    }

    fn playing(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.state().playing.lock()
    }

    fn may_open(&self) -> Result<(), String> {
        super::require_license(self.state())
    }

    fn account(&self) -> Value {
        api::account_json(&self.state().account.status())
    }

    fn changed(&self, change: Change) {
        let _ = self.app.emit("remote", change.as_str());
    }
}

/// setup에서 부른다. 설정 파일의 api 항목대로 연다.
pub fn start(app: &AppHandle) {
    let state = app.state::<AppState>();
    let cfg = config::load_json::<Settings>(&state.paths.settings).map(|s| s.api).unwrap_or_default();
    let host = GuiHost { app: app.clone(), paths: state.paths.clone(), logs: state.logs.clone() };
    app.manage(ApiServer::start(Arc::new(host), &cfg));
}

#[tauri::command]
pub fn api_status(api: State<'_, ApiServer>) -> ApiStatus {
    api.status()
}
