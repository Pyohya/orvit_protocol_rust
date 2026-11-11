//! 로그인과 라이선스.
//!
//! - 계정은 Neon Auth. 세션 쿠키는 Windows 자격 증명 관리자에(vault.rs), 15분짜리 JWT는 메모리에만 둔다.
//! - 라이선스는 홈페이지(orvit_protocol_web)의 /api. 이 PC를 등록하면 서버가 서명한 임대(lease.rs)를 받는다.
//! - 임대는 14일짜리다. 켜 둔 동안 6시간마다(실패하면 15분마다) 새로 받는다. 서버가 해제, 만료, 정지라고
//!   분명히 답할 때만 임대를 버리고, 연결이 안 되는 것만으로는 버리지 않는다.
//! - 라이선스 확인은 씬을 새로 열 때만 한다 (gui::require_license). 이미 열린 씬은 무슨 일이 있어도 멈추지 않는다.
//!
//! 이메일, 화면에 보일 라이선스 정보, 임대는 데이터 폴더의 account.json에 둔다. 비밀값은 없다.

mod lease;
mod machine;
mod remote;
mod vault;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use self::machine::Machine;
use self::remote::{By, Error, Granted, Http, NEEDS_VERIFICATION, Remote, Session, VERIFIED_SIGN_IN};
use self::vault::{CredentialStore, Vault};
use crate::paths::AppPaths;

pub use self::remote::{LicenseView, SITE_URL};

/// 자격 증명 관리자의 항목 이름
const VAULT_TARGET: &str = "Orvit Protocol/session";
const REFRESH: u64 = 6 * 3600;
/// 확인이 실패했을 때 다시 해 보는 간격
const RETRY: u64 = 15 * 60;
/// PC 시계가 이만큼 넘게 뒤로 가 있으면 임대를 믿지 않는다
const CLOCK_SLACK: u64 = 24 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    /// 로그인했으면 있다. 비밀번호는 어디에도 저장하지 않는다
    pub email: Option<String>,
    pub user_id: Option<String>,
    pub signed_in_at: u64,
    /// 마지막으로 받은 라이선스 정보 (화면용)
    pub license: Option<LicenseView>,
    pub activation_id: Option<String>,
    pub lease: Option<String>,
    /// 마지막으로 서버에서 확인한 시각
    pub checked_at: u64,
    /// 마지막 확인이 서버에 닿지 않았으면 그 이유
    pub offline: Option<String>,
    /// 라이선스를 더 쓸 수 없게 된 이유 (다른 PC에서 해제, 만료, 정지)
    pub problem: Option<String>,
    /// 지금까지 본 가장 늦은 시각. 시계를 되돌려 임대를 늘리지 못하게
    pub clock: u64,
    /// 로그아웃한 뒤에도 로그인 칸에 채워 둘 이메일
    pub last_email: Option<String>,
}

impl Account {
    fn signed_out(&mut self) {
        let last_email = self.email.take().or(self.last_email.take());
        *self = Account { last_email, clock: self.clock, ..Account::default() };
    }
}

/// UI와 로컬 API에 보이는 상태
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub email: Option<String>,
    pub last_email: Option<String>,
    pub signed_in_at: u64,
    /// 지금 씬을 열 수 있다
    pub licensed: bool,
    pub license: Option<LicenseView>,
    pub activation_id: Option<String>,
    /// 오프라인으로 이때까지 쓸 수 있다
    pub valid_until: Option<u64>,
    pub checked_at: u64,
    pub offline: Option<String>,
    pub problem: Option<String>,
    pub machine_name: String,
    /// 홈페이지 (비밀번호 찾기, 웹 계정 화면)
    pub site: String,
    /// 가입 확인 코드를 기다리는 이메일. 있으면 로그인 창이 코드 칸을 띄운다
    pub verify_email: Option<String>,
}

pub struct Accounts {
    file: PathBuf,
    state: Mutex<Account>,
    vault: Box<dyn Vault>,
    remote: Box<dyn Remote>,
    machine: Machine,
    lease_key: [u8; 32],
    jwt: Mutex<Option<(String, u64)>>,
    last_try: AtomicU64,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
    /// 가입 확인 코드를 기다리는 이메일. 앱을 끄면 잊는다
    pending: Mutex<Option<String>>,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// JWT의 exp. 서명은 서버가 본다
fn jwt_exp(jwt: &str) -> Option<u64> {
    use base64::Engine;
    let payload = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice::<serde_json::Value>(&bytes).ok()?["exp"].as_u64()
}

impl Accounts {
    pub fn open(paths: &AppPaths) -> Arc<Self> {
        Arc::new(Self::with(
            paths.account.clone(),
            Box::new(CredentialStore::new(VAULT_TARGET)),
            Box::new(Http::from_env()),
            Machine::detect(&paths.data),
            lease::PUBLIC_KEY,
            Box::new(unix_now),
        ))
    }

    fn with(
        file: PathBuf,
        vault: Box<dyn Vault>,
        remote: Box<dyn Remote>,
        machine: Machine,
        lease_key: [u8; 32],
        clock: Box<dyn Fn() -> u64 + Send + Sync>,
    ) -> Self {
        let mut a: Account = orvit_core::config::load_json(&file).unwrap_or_default();
        // 자격 증명 관리자에서 지웠거나 예전 임시 계정 파일이면 로그아웃 상태로 시작한다
        if a.email.is_some() && (a.user_id.is_none() || vault.get().is_none()) {
            a.signed_out();
        }
        Self {
            file,
            state: Mutex::new(a),
            vault,
            remote,
            machine,
            lease_key,
            jwt: Mutex::new(None),
            last_try: AtomicU64::new(0),
            clock,
            pending: Mutex::new(None),
        }
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    fn save(&self, a: &Account) {
        if let Err(e) = orvit_core::config::save_json(&self.file, a) {
            tracing::error!("계정 정보를 저장하지 못했어요: {e}");
        }
    }

    /// 요청을 보낸 계정이 아직 그대로일 때만 고친다 (그 사이에 로그아웃했을 수 있다)
    fn edit_if(&self, user: &str, f: impl FnOnce(&mut Account)) {
        let mut a = self.state.lock();
        if a.user_id.as_deref() == Some(user) {
            f(&mut a);
            self.save(&a);
        }
    }

    fn signed_in_user(&self) -> Option<String> {
        let a = self.state.lock();
        a.email.as_ref().and(a.user_id.clone())
    }

    fn check_lease(&self, a: &Account, now: u64) -> Result<lease::Claims, String> {
        let lease = a.lease.as_deref().ok_or("라이선스 등록이 필요합니다.")?;
        let c = lease::verify(&self.lease_key, lease)?;
        if a.user_id.as_deref() != Some(c.sub.as_str()) || c.mid != self.machine.id {
            return Err("이 계정이나 이 PC의 라이선스가 아니에요. 다시 등록해 주세요.".into());
        }
        if now + CLOCK_SLACK < a.clock || now + CLOCK_SLACK < c.iat {
            return Err("PC 시계가 뒤로 가 있어요. 시간을 맞추고 인터넷에 연결해서 다시 확인해 주세요.".into());
        }
        if now >= c.exp {
            return Err(if c.lic_exp.is_some_and(|e| now >= e) {
                "라이선스 기간이 끝났어요.".into()
            } else {
                "오프라인으로 쓸 수 있는 기간이 지났어요. 인터넷에 연결해서 라이선스를 확인해 주세요.".into()
            });
        }
        Ok(c)
    }

    pub fn status(&self) -> Status {
        let now = self.now();
        let a = self.state.lock();
        let lease = self.check_lease(&a, now);
        Status {
            email: a.email.clone(),
            last_email: a.last_email.clone(),
            signed_in_at: a.signed_in_at,
            licensed: a.email.is_some() && lease.is_ok(),
            license: a.license.clone(),
            activation_id: a.activation_id.clone(),
            valid_until: lease.as_ref().ok().map(|c| c.exp),
            checked_at: a.checked_at,
            offline: a.offline.clone(),
            problem: a.problem.clone().or_else(|| a.lease.as_ref().and(lease.err())),
            machine_name: self.machine.name.clone(),
            site: SITE_URL.to_string(),
            verify_email: self.pending.lock().clone(),
        }
    }

    /// 씬을 열기 전에. 네트워크는 쓰지 않는다
    pub fn require(&self) -> Result<(), String> {
        let now = self.now();
        let mut a = self.state.lock();
        if a.email.is_none() {
            return Err("로그인이 필요합니다.".into());
        }
        let r = self.check_lease(&a, now).map(|_| ());
        if now > a.clock {
            a.clock = now;
            self.save(&a);
        }
        r.map_err(|e| a.problem.clone().unwrap_or(e))
    }

    pub fn sign_up(&self, email: &str, password: &str) -> Result<Status, String> {
        let email = email.trim();
        if !email.contains('@') {
            return Err("이메일 형식이 맞지 않아요.".into());
        }
        if password.chars().count() < 8 {
            return Err("비밀번호는 8자 이상이어야 해요.".into());
        }
        match self.remote.sign_up(email, password) {
            Ok(s) => {
                tracing::info!("{email}(으)로 가입했어요");
                self.start(s, email)
            }
            // 가입 확인을 켜 두면 계정은 만들어지고 Neon Auth가 코드를 메일로 보낸다
            Err(Error::Rejected { code, .. }) if code == NEEDS_VERIFICATION => {
                tracing::info!("{email}(으)로 가입했어요. 메일 확인을 기다려요");
                Ok(self.wait_for_code(email))
            }
            Err(e) => Err(e.message()),
        }
    }

    pub fn sign_in(&self, email: &str, password: &str) -> Result<Status, String> {
        let email = email.trim();
        if email.is_empty() || password.is_empty() {
            return Err("이메일과 비밀번호를 입력해 주세요.".into());
        }
        match self.remote.sign_in(email, password) {
            Ok(s) => self.start(s, email),
            // 가입 확인을 안 끝낸 계정: 새 코드를 보내고 코드 칸으로
            Err(Error::Rejected { code, .. }) if code == "EMAIL_NOT_VERIFIED" => {
                if let Err(e) = self.remote.send_code(email) {
                    tracing::warn!("가입 확인 코드를 보내지 못했어요: {}", e.message());
                }
                Ok(self.wait_for_code(email))
            }
            Err(e) => Err(e.message()),
        }
    }

    fn wait_for_code(&self, email: &str) -> Status {
        *self.pending.lock() = Some(email.to_string());
        let mut a = self.state.lock();
        a.last_email = Some(email.to_string());
        self.save(&a);
        drop(a);
        self.status()
    }

    /// 메일로 받은 6자리 코드로 가입을 마치고 로그인한다
    pub fn verify_email(&self, code: &str) -> Result<Status, String> {
        let email = self.pending.lock().clone().ok_or("가입이나 로그인부터 다시 해 주세요.")?;
        let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
        if code.len() != 6 {
            return Err("메일로 받은 6자리 숫자를 넣어 주세요.".into());
        }
        match self.remote.verify(&email, &code) {
            Ok(s) => {
                *self.pending.lock() = None;
                tracing::info!("{email} 가입 확인을 마쳤어요");
                self.start(s, &email)
            }
            Err(Error::Rejected { code, message }) if code == VERIFIED_SIGN_IN => {
                *self.pending.lock() = None;
                Err(message)
            }
            Err(e) => Err(e.message()),
        }
    }

    /// 가입 확인 코드를 다시 보낸다
    pub fn resend_code(&self) -> Result<(), String> {
        let email = self.pending.lock().clone().ok_or("가입이나 로그인부터 다시 해 주세요.")?;
        self.remote.send_code(&email).map_err(|e| e.message())
    }

    /// 코드 칸을 닫고 로그인 화면으로
    pub fn cancel_verify(&self) -> Status {
        *self.pending.lock() = None;
        self.status()
    }

    fn start(&self, mut s: Session, email: &str) -> Result<Status, String> {
        if s.user_id.is_empty() {
            return Err("로그인 서버 응답을 읽지 못했어요.".into());
        }
        if s.email.is_empty() {
            s.email = email.to_string();
        }
        self.vault.set(&s.cookie)?;
        *self.jwt.lock() = None;
        let now = self.now();
        {
            let mut a = self.state.lock();
            // 다른 계정이면 앞 계정의 라이선스 정보는 버린다
            if a.user_id.as_deref() != Some(s.user_id.as_str()) {
                a.signed_out();
            }
            a.email = Some(s.email.clone());
            a.last_email = Some(s.email.clone());
            a.user_id = Some(s.user_id.clone());
            a.signed_in_at = now;
            self.save(&a);
        }
        tracing::info!("{}(으)로 로그인했어요", s.email);
        // 이 PC가 이미 이 계정으로 등록돼 있으면 키 없이 바로 쓸 수 있다
        Ok(self.check_in())
    }

    /// 서버 쪽 세션은 따로 스레드에서 끝낸다. 오프라인이어도 바로 돌아온다
    pub fn sign_out(self: &Arc<Self>) -> Status {
        if let Some(cookie) = self.vault.get() {
            let me = self.clone();
            let _ =
                std::thread::Builder::new().name("orvit-sign-out".into()).spawn(move || me.remote.sign_out(&cookie));
        }
        self.vault.clear();
        *self.jwt.lock() = None;
        let mut a = self.state.lock();
        a.signed_out();
        self.save(&a);
        drop(a);
        tracing::info!("로그아웃했어요");
        self.status()
    }

    fn jwt(&self) -> Result<String, Error> {
        let now = self.now();
        if let Some((t, exp)) = self.jwt.lock().as_ref()
            && *exp > now + 60
        {
            return Ok(t.clone());
        }
        let cookie = self.vault.get().ok_or_else(|| Error::Unauthorized("다시 로그인해 주세요.".into()))?;
        let t = self.remote.token(&cookie)?;
        let exp = jwt_exp(&t).unwrap_or(now + 300);
        *self.jwt.lock() = Some((t.clone(), exp));
        Ok(t)
    }

    fn call<T>(&self, f: impl Fn(&str) -> Result<T, Error>) -> Result<T, Error> {
        match f(&self.jwt()?) {
            // JWT가 막 만료됐을 수 있다. 새로 받아서 한 번만 다시
            Err(Error::Unauthorized(_)) => {
                *self.jwt.lock() = None;
                // 로그인이 정말 끝났으면 여기 jwt()에서 Unauthorized가 난다. 로그인 서버가 방금 내준
                // JWT를 라이선스 서버가 또 거절하면 그쪽 확인이 고장 난 것이라, 연결이 안 된 것으로 본다
                match f(&self.jwt()?) {
                    Err(Error::Unauthorized(m)) => {
                        Err(Error::Offline(format!("라이선스 서버가 로그인을 확인하지 못했어요: {m}")))
                    }
                    r => r,
                }
            }
            r => r,
        }
    }

    fn session_ended(&self, user: &str) {
        tracing::info!("로그인이 만료됐어요. 다시 로그인해야 해요");
        self.vault.clear();
        *self.jwt.lock() = None;
        self.edit_if(user, Account::signed_out);
    }

    fn fail(&self, user: &str, e: Error) -> String {
        if matches!(e, Error::Unauthorized(_)) {
            self.session_ended(user);
        }
        e.message()
    }

    fn store(&self, user: &str, g: Granted) {
        let now = self.now();
        self.edit_if(user, |a| {
            a.lease = Some(g.lease);
            a.activation_id = Some(g.activation_id);
            a.license = Some(g.license);
            a.checked_at = now;
            a.offline = None;
            a.problem = None;
            // 서버가 방금 확인해 줬으니 예전에 본 시각은 잊는다
            a.clock = now;
        });
    }

    /// 서버에서 이 PC의 임대를 새로 받는다. 실패해도 오류는 상태(offline, problem)로만 남긴다
    pub fn check_in(&self) -> Status {
        let Some(user) = self.signed_in_user() else { return self.status() };
        let now = self.now();
        self.last_try.store(now, Ordering::Relaxed);
        let had_lease = self.state.lock().lease.is_some();
        match self.call(|jwt| self.remote.check_in(jwt, &self.machine)) {
            Ok(g) => self.store(&user, g),
            Err(Error::Offline(e)) => {
                tracing::warn!("라이선스 서버에 닿지 않아요. 받아 둔 라이선스로 계속 써요: {e}");
                self.edit_if(&user, |a| a.offline = Some(e));
            }
            Err(Error::Unauthorized(_)) => self.session_ended(&user),
            Err(Error::Rejected { code, message }) => {
                let problem = match code.as_str() {
                    "not_activated" if !had_lease => None,
                    "not_activated" => {
                        Some("다른 곳에서 이 PC의 라이선스 등록을 해제했어요. 다시 등록해 주세요.".to_string())
                    }
                    "license_revoked" | "license_suspended" | "license_expired" => Some(message),
                    // 그 밖의 거절(없는 주소, 읽지 못한 요청)은 라이선스가 어떻다는 답이 아니다.
                    // 홈페이지를 잘못 배포한 것일 수 있으니 받아 둔 임대는 그대로 둔다
                    _ => {
                        tracing::warn!(
                            "라이선스 서버가 확인을 처리하지 못했어요. 받아 둔 라이선스로 계속 써요: {message} ({code})"
                        );
                        self.edit_if(&user, |a| a.offline = Some(message));
                        return self.status();
                    }
                };
                if let Some(p) = &problem {
                    tracing::warn!("라이선스를 더 쓸 수 없어요: {p}");
                }
                self.edit_if(&user, |a| {
                    a.lease = None;
                    a.activation_id = None;
                    a.offline = None;
                    a.checked_at = now;
                    a.problem = problem;
                    // 만료나 정지면 무슨 라이선스였는지는 계속 보여 준다
                    if code == "not_activated" {
                        a.license = None;
                    }
                });
            }
        }
        self.status()
    }

    /// 이 계정의 라이선스 목록 (등록 창에서 키 없이 고르기, 자리가 찼을 때 PC 목록)
    pub fn licenses(&self) -> Result<Vec<LicenseView>, String> {
        let user = self.signed_in_user().ok_or("먼저 로그인하세요.")?;
        self.call(|jwt| self.remote.licenses(jwt, &self.machine)).map_err(|e| self.fail(&user, e))
    }

    pub fn activate(&self, key: &str) -> Result<Status, String> {
        let key = normalize_key(key);
        if key.len() != 19 {
            return Err("키 16자리를 모두 입력해 주세요.".into());
        }
        self.activate_by(By::Key(&key))
    }

    /// 키 없이, 이 계정에 이미 있는 라이선스로
    pub fn activate_owned(&self, license_id: &str) -> Result<Status, String> {
        self.activate_by(By::License(license_id))
    }

    fn activate_by(&self, by: By<'_>) -> Result<Status, String> {
        let user = self.signed_in_user().ok_or("먼저 로그인하세요.")?;
        let g = self.call(|jwt| self.remote.activate(jwt, by, &self.machine)).map_err(|e| self.fail(&user, e))?;
        self.store(&user, g);
        tracing::info!("이 PC에 라이선스를 등록했어요");
        Ok(self.status())
    }

    /// 이 PC의 등록을 푼다. 서버가 확인해 줘야 지운다 (오프라인이면 오류)
    pub fn deactivate(&self) -> Result<Status, String> {
        let user = self.signed_in_user().ok_or("먼저 로그인하세요.")?;
        let id = self.state.lock().activation_id.clone().ok_or("이 PC에 등록된 라이선스가 없어요.")?;
        self.release_remote(&user, &id)?;
        self.edit_if(&user, |a| {
            a.lease = None;
            a.activation_id = None;
            a.license = None;
            a.problem = None;
            a.offline = None;
        });
        tracing::info!("이 PC의 라이선스 등록을 해제했어요");
        Ok(self.status())
    }

    /// 다른 PC의 등록을 푼다 (그 PC가 고장 났거나 손에 없을 때)
    pub fn release(&self, activation_id: &str) -> Result<Status, String> {
        if self.state.lock().activation_id.as_deref() == Some(activation_id) {
            return self.deactivate();
        }
        let user = self.signed_in_user().ok_or("먼저 로그인하세요.")?;
        self.release_remote(&user, activation_id)?;
        tracing::info!("다른 PC의 라이선스 등록을 해제했어요");
        // 화면의 PC 목록을 새로 받는다
        if self.state.lock().activation_id.is_some() {
            return Ok(self.check_in());
        }
        Ok(self.status())
    }

    fn release_remote(&self, user: &str, activation_id: &str) -> Result<(), String> {
        match self.call(|jwt| self.remote.release(jwt, activation_id, &self.machine)) {
            Ok(()) => Ok(()),
            Err(Error::Rejected { code, .. }) if code == "activation_not_found" => Ok(()),
            Err(e) => Err(self.fail(user, e)),
        }
    }

    /// 켜 둔 동안 임대를 새로 받는 스레드. 확인할 때마다 `notify`를 부른다
    pub fn spawn(self: &Arc<Self>, notify: impl Fn(Status) + Send + 'static) {
        let me = self.clone();
        let _ = std::thread::Builder::new().name("orvit-license".into()).spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            loop {
                let now = me.now();
                let offline = me.state.lock().offline.is_some();
                let last = me.last_try.load(Ordering::Relaxed);
                let due = last == 0 || now.saturating_sub(last) >= if offline { RETRY } else { REFRESH };
                if due && me.signed_in_user().is_some() {
                    notify(me.check_in());
                }
                {
                    // 시계 되돌리기를 알아채려고 한 시간에 한 번 시각을 남긴다
                    let mut a = me.state.lock();
                    if now >= a.clock + 3600 {
                        a.clock = now;
                        me.save(&a);
                    }
                }
                std::thread::sleep(Duration::from_secs(60));
            }
        });
    }
}

/// Upper-case, keep letters and digits, group by four: `abcd1234efgh` -> `ABCD-1234-EFGH`.
pub fn normalize_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    chars.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests;
