//! 로그인 창, 라이선스 등록 창, 설정의 "계정과 라이선스"가 부르는 명령.
//! 서버에 가는 명령은 화면이 멈추지 않게 블로킹 스레드에서 돈다.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, State};

use super::{AppState, Res};
use crate::account::{Accounts, LicenseView, Status};

/// setup에서 부른다. 켜 둔 동안 라이선스를 새로 받을 때마다 `account` 이벤트를 보낸다.
pub fn start(app: &AppHandle) {
    let handle = app.clone();
    app.state::<AppState>().account.spawn(move |s| {
        let _ = handle.emit("account", s);
    });
}

async fn blocking<T: Send + 'static>(app: &AppHandle, f: impl FnOnce(&Arc<Accounts>) -> T + Send + 'static) -> Res<T> {
    let acc = app.state::<AppState>().account.clone();
    tauri::async_runtime::spawn_blocking(move || f(&acc)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn account_get(s: State<'_, AppState>) -> Status {
    s.account.status()
}

#[tauri::command]
pub async fn account_sign_up(app: AppHandle, email: String, password: String) -> Res<Status> {
    blocking(&app, move |a| a.sign_up(&email, &password)).await?
}

#[tauri::command]
pub async fn account_sign_in(app: AppHandle, email: String, password: String) -> Res<Status> {
    blocking(&app, move |a| a.sign_in(&email, &password)).await?
}

/// 메일로 받은 가입 확인 코드
#[tauri::command]
pub async fn account_verify_email(app: AppHandle, code: String) -> Res<Status> {
    blocking(&app, move |a| a.verify_email(&code)).await?
}

#[tauri::command]
pub async fn account_resend_code(app: AppHandle) -> Res<()> {
    blocking(&app, |a| a.resend_code()).await?
}

#[tauri::command]
pub fn account_cancel_verify(s: State<'_, AppState>) -> Status {
    s.account.cancel_verify()
}

#[tauri::command]
pub fn account_sign_out(s: State<'_, AppState>) -> Status {
    s.account.sign_out()
}

#[tauri::command]
pub async fn account_licenses(app: AppHandle) -> Res<Vec<LicenseView>> {
    blocking(&app, |a| a.licenses()).await?
}

#[tauri::command]
pub async fn account_activate(app: AppHandle, key: String) -> Res<Status> {
    blocking(&app, move |a| a.activate(&key)).await?
}

#[tauri::command]
pub async fn account_activate_owned(app: AppHandle, license_id: String) -> Res<Status> {
    blocking(&app, move |a| a.activate_owned(&license_id)).await?
}

/// 이 PC에서 해제
#[tauri::command]
pub async fn account_deactivate(app: AppHandle) -> Res<Status> {
    blocking(&app, |a| a.deactivate()).await?
}

/// 다른 PC의 등록 해제
#[tauri::command]
pub async fn account_release(app: AppHandle, activation_id: String) -> Res<Status> {
    blocking(&app, move |a| a.release(&activation_id)).await?
}

/// 지금 서버에서 다시 확인
#[tauri::command]
pub async fn account_refresh(app: AppHandle) -> Res<Status> {
    blocking(&app, |a| a.check_in()).await
}
