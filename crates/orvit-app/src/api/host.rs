//! API가 앱 상태에 닿는 통로. GUI(`gui/remote.rs`)와 headless가 각자 구현한다.

use std::path::PathBuf;

use orvit_core::logbuf::LogBuffer;
use parking_lot::{Mutex, MutexGuard};
use serde_json::{Value, json};

use crate::account::{Accounts, Status};
use crate::paths::AppPaths;
use crate::runtime::Runtime;

/// API가 화면 밖에서 바꾼 것. GUI는 이걸 받고 화면을 다시 읽는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// 설정이나 열린 씬 내용
    Workspace,
    Opened,
    Closed,
    /// 씬 파일 목록
    Scenes,
}

impl Change {
    pub fn as_str(self) -> &'static str {
        match self {
            Change::Workspace => "workspace",
            Change::Opened => "opened",
            Change::Closed => "closed",
            Change::Scenes => "scenes",
        }
    }
}

/// 잠금 순서는 항상 `runtime()` 다음 `playing()`. 둘을 동시에 잡지 않는 게 제일 좋다.
pub trait Host: Send + Sync + 'static {
    fn paths(&self) -> &AppPaths;
    fn logs(&self) -> &LogBuffer;
    /// "gui" 또는 "headless"
    fn mode(&self) -> &'static str;
    /// 열린 씬의 런타임. 허브에 있으면 None.
    fn runtime(&self) -> MutexGuard<'_, Option<Runtime>>;
    /// 재생 중인 테이크 경로 (텔레메트리의 플레이어 이름용)
    fn playing(&self) -> MutexGuard<'_, Option<PathBuf>>;
    /// 씬을 새로 열어도 되는지. GUI는 로그인과 라이선스를 본다.
    fn may_open(&self) -> Result<(), String>;
    fn account(&self) -> Value;
    fn changed(&self, change: Change);
}

pub fn account_json(acc: &Status) -> Value {
    json!({
        "signed_in": acc.email.is_some(),
        "licensed": acc.licensed,
        "edition": acc.license.as_ref().map(|l| l.plan.clone()),
    })
}

/// `orvit headless`와 테스트용. 화면이 없으니 알림은 버린다.
pub struct HeadlessHost {
    paths: AppPaths,
    logs: LogBuffer,
    rt: Mutex<Option<Runtime>>,
    playing: Mutex<Option<PathBuf>>,
    /// 씬을 열기 전에 확인할 계정. 테스트는 계정이 없어서 None(확인 안 함)
    account: Option<std::sync::Arc<Accounts>>,
}

impl HeadlessHost {
    /// 라이선스 확인 없이. 테스트용
    #[cfg(test)]
    pub fn new(paths: AppPaths, logs: LogBuffer, rt: Option<Runtime>) -> Self {
        Self { paths, logs, rt: Mutex::new(rt), playing: Mutex::new(None), account: None }
    }

    /// 창과 같은 규칙: 로그인하고 이 PC에 라이선스를 등록해야 씬을 연다
    pub fn licensed(
        paths: AppPaths,
        logs: LogBuffer,
        rt: Option<Runtime>,
        account: std::sync::Arc<Accounts>,
    ) -> Self {
        Self { paths, logs, rt: Mutex::new(rt), playing: Mutex::new(None), account: Some(account) }
    }
}

impl Host for HeadlessHost {
    fn paths(&self) -> &AppPaths {
        &self.paths
    }

    fn logs(&self) -> &LogBuffer {
        &self.logs
    }

    fn mode(&self) -> &'static str {
        "headless"
    }

    fn runtime(&self) -> MutexGuard<'_, Option<Runtime>> {
        self.rt.lock()
    }

    fn playing(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.playing.lock()
    }

    fn may_open(&self) -> Result<(), String> {
        match &self.account {
            Some(a) => a.require(),
            None => Ok(()),
        }
    }

    fn account(&self) -> Value {
        match &self.account {
            Some(a) => account_json(&a.status()),
            None => account_json(&Accounts::open(&self.paths).status()),
        }
    }

    fn changed(&self, change: Change) {
        tracing::debug!("API 변경 알림: {}", change.as_str());
    }
}
