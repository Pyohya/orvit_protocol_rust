//! 가짜 서버로 로그인, 등록, 오프라인 유예, 해제를 돌려 본다. 임대는 테스트 키로 진짜 서명한다.

use std::sync::atomic::AtomicBool;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signer, SigningKey};

use super::remote::ActivationView;
use super::vault::Memory;
use super::*;

const DAY: u64 = 86400;
const T0: u64 = 1_800_000_000;
const SEED: [u8; 32] = [9; 32];

#[derive(Default)]
struct World {
    activated: Option<String>,
    revoked: bool,
    session_valid: bool,
    /// Neon Auth의 Verify at Sign-up이 켜진 것처럼
    verify_required: bool,
    verified: bool,
    codes_sent: u32,
    /// 라이선스 API가 check-in에 이 오류로 답한다 (서버 쪽 실수 흉내)
    check_in_error: Option<Error>,
}

struct Fake {
    clock: Arc<AtomicU64>,
    offline: Arc<AtomicBool>,
    world: Arc<Mutex<World>>,
}

impl Fake {
    fn up(&self) -> Result<(), Error> {
        if self.offline.load(Ordering::Relaxed) { Err(Error::Offline("연결 안 됨".into())) } else { Ok(()) }
    }

    fn grant(&self, m: &Machine) -> Granted {
        let now = self.clock.load(Ordering::Relaxed);
        let claims = serde_json::json!({
            "v": 1, "lid": "lic-1", "aid": "act-1", "sub": "user-1", "mid": m.id, "plan": "standard",
            "seats": 1, "lic_exp": null, "iat": now, "exp": now + 14 * DAY,
        });
        let body = URL_SAFE_NO_PAD.encode(claims.to_string());
        let sig = SigningKey::from_bytes(&SEED).sign(body.as_bytes());
        Granted {
            lease: format!("{body}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes())),
            activation_id: "act-1".into(),
            license: LicenseView {
                id: "lic-1".into(),
                key_hint: "****-****-****-ABCD".into(),
                plan: "standard".into(),
                seats: 1,
                status: "active".into(),
                expires_at: None,
                activations: vec![ActivationView {
                    id: "act-1".into(),
                    machine_name: m.name.clone(),
                    activated_at: now,
                    last_seen_at: now,
                    this_machine: true,
                }],
            },
        }
    }

    fn session(&self) -> Result<Session, Error> {
        self.up()?;
        self.world.lock().session_valid = true;
        Ok(Session { cookie: "s=1".into(), user_id: "user-1".into(), email: "a@example.com".into() })
    }
}

impl Remote for Fake {
    fn sign_up(&self, _: &str, _: &str) -> Result<Session, Error> {
        self.up()?;
        let mut w = self.world.lock();
        if w.verify_required && !w.verified {
            w.codes_sent += 1;
            return Err(Error::Rejected { code: NEEDS_VERIFICATION.into(), message: "코드를 넣어 주세요.".into() });
        }
        drop(w);
        self.session()
    }

    fn sign_in(&self, _: &str, password: &str) -> Result<Session, Error> {
        if password != "password-1" {
            self.up()?;
            return Err(Error::Rejected {
                code: "INVALID_EMAIL_OR_PASSWORD".into(),
                message: "이메일이나 비밀번호가 맞지 않아요.".into(),
            });
        }
        {
            let w = self.world.lock();
            if w.verify_required && !w.verified {
                return Err(Error::Rejected { code: "EMAIL_NOT_VERIFIED".into(), message: "메일 확인 먼저".into() });
            }
        }
        self.session()
    }

    fn send_code(&self, _: &str) -> Result<(), Error> {
        self.up()?;
        self.world.lock().codes_sent += 1;
        Ok(())
    }

    fn verify(&self, _: &str, code: &str) -> Result<Session, Error> {
        self.up()?;
        if code != "123456" {
            return Err(Error::Rejected { code: "INVALID_OTP".into(), message: "코드가 맞지 않아요.".into() });
        }
        self.world.lock().verified = true;
        self.session()
    }

    fn sign_out(&self, _: &str) {
        self.world.lock().session_valid = false;
    }

    fn token(&self, _: &str) -> Result<String, Error> {
        self.up()?;
        if !self.world.lock().session_valid {
            return Err(Error::Unauthorized("로그인이 만료됐어요.".into()));
        }
        let exp = self.clock.load(Ordering::Relaxed) + 900;
        Ok(format!("h.{}.s", URL_SAFE_NO_PAD.encode(format!(r#"{{"exp":{exp}}}"#))))
    }

    fn licenses(&self, _: &str, _: &Machine) -> Result<Vec<LicenseView>, Error> {
        self.up()?;
        Ok(vec![])
    }

    fn activate(&self, _: &str, by: By<'_>, m: &Machine) -> Result<Granted, Error> {
        self.up()?;
        if let By::Key(k) = by
            && k != "ABCD-ABCD-ABCD-ABCD"
        {
            return Err(Error::Rejected { code: "key_not_found".into(), message: "없는 키예요.".into() });
        }
        self.world.lock().activated = Some(m.id.clone());
        Ok(self.grant(m))
    }

    fn check_in(&self, _: &str, m: &Machine) -> Result<Granted, Error> {
        self.up()?;
        let w = self.world.lock();
        if let Some(e) = &w.check_in_error {
            return Err(e.clone());
        }
        if w.revoked {
            return Err(Error::Rejected {
                code: "license_revoked".into(), message: "취소된 라이선스예요.".into()
            });
        }
        if w.activated.as_deref() != Some(m.id.as_str()) {
            return Err(Error::Rejected {
                code: "not_activated".into(),
                message: "이 PC에 등록된 라이선스가 없어요.".into(),
            });
        }
        drop(w);
        Ok(self.grant(m))
    }

    fn release(&self, _: &str, _: &str, _: &Machine) -> Result<(), Error> {
        self.up()?;
        self.world.lock().activated = None;
        Ok(())
    }
}

struct Rig {
    acc: Arc<Accounts>,
    clock: Arc<AtomicU64>,
    offline: Arc<AtomicBool>,
    world: Arc<Mutex<World>>,
    file: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let file = std::env::temp_dir().join(format!("orvit-account-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let clock = Arc::new(AtomicU64::new(T0));
        let offline = Arc::new(AtomicBool::new(false));
        let world = Arc::new(Mutex::new(World::default()));
        let acc = Arc::new(Self::open(&file, &clock, &offline, &world));
        Self { acc, clock, offline, world, file }
    }

    /// 앱을 다시 켠 것처럼 같은 파일로 새로 연다 (자격 증명은 새 메모리)
    fn open(file: &PathBuf, clock: &Arc<AtomicU64>, offline: &Arc<AtomicBool>, world: &Arc<Mutex<World>>) -> Accounts {
        let fake = Fake { clock: clock.clone(), offline: offline.clone(), world: world.clone() };
        let c = clock.clone();
        let vault = Memory::default();
        vault.set("s=1").unwrap();
        Accounts::with(
            file.clone(),
            Box::new(vault),
            Box::new(fake),
            Machine { id: "a".repeat(64), name: "STREAM-PC".into() },
            SigningKey::from_bytes(&SEED).verifying_key().to_bytes(),
            Box::new(move || c.load(Ordering::Relaxed)),
        )
    }

    fn advance(&self, secs: u64) {
        self.clock.fetch_add(secs, Ordering::Relaxed);
    }

    fn offline(&self, v: bool) {
        self.offline.store(v, Ordering::Relaxed);
    }

    fn activated(&self) -> Status {
        self.acc.sign_up("a@example.com", "password-1").unwrap();
        self.acc.activate("abcd abcd-abcd abcd").unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

#[test]
fn keys_are_normalized() {
    assert_eq!(normalize_key(" abcd-1234 efgh5678 "), "ABCD-1234-EFGH-5678");
    assert_eq!(normalize_key(""), "");
}

#[test]
fn sign_up_then_register_this_pc() {
    let r = Rig::new("register");
    assert_eq!(r.acc.require().unwrap_err(), "로그인이 필요합니다.");
    let st = r.acc.sign_up("a@example.com", "password-1").unwrap();
    assert_eq!(st.email.as_deref(), Some("a@example.com"));
    assert!(!st.licensed);
    assert_eq!(st.problem, None);
    assert_eq!(r.acc.require().unwrap_err(), "라이선스 등록이 필요합니다.");

    assert!(r.acc.activate("WRON-GKEY-2345-6789").unwrap_err().contains("없는 키"));
    assert!(r.acc.activate("ABCD").unwrap_err().contains("16자리"));
    let st = r.acc.activate("abcd abcd-abcd abcd").unwrap();
    assert!(st.licensed);
    assert_eq!(st.valid_until, Some(T0 + 14 * DAY));
    assert_eq!(st.license.unwrap().activations[0].machine_name, "STREAM-PC");
    r.acc.require().unwrap();
}

#[test]
fn keeps_working_offline_for_the_grace_period() {
    let r = Rig::new("grace");
    r.activated();
    r.offline(true);
    r.advance(13 * DAY);
    let st = r.acc.check_in();
    assert!(st.licensed, "{st:?}");
    assert!(st.offline.is_some());
    r.acc.require().unwrap();

    r.advance(DAY + 1);
    let st = r.acc.check_in();
    assert!(!st.licensed);
    assert!(r.acc.require().unwrap_err().contains("오프라인으로 쓸 수 있는 기간"));

    // 연결되면 바로 다시 쓸 수 있다
    r.offline(false);
    let st = r.acc.check_in();
    assert!(st.licensed);
    assert_eq!(st.offline, None);
    assert_eq!(st.valid_until, Some(T0 + 28 * DAY + 1));
}

#[test]
fn survives_a_restart_from_the_saved_file() {
    let r = Rig::new("restart");
    r.activated();
    r.offline(true);
    let again = Rig::open(&r.file, &r.clock, &r.offline, &r.world);
    assert!(again.status().licensed);
    again.require().unwrap();
}

#[test]
fn only_a_clear_answer_from_the_server_drops_the_lease() {
    let r = Rig::new("revoke");
    r.activated();
    r.world.lock().revoked = true;
    let st = r.acc.check_in();
    assert!(!st.licensed);
    assert_eq!(st.problem.as_deref(), Some("취소된 라이선스예요."));
    assert_eq!(r.acc.require().unwrap_err(), "취소된 라이선스예요.");
    // 무슨 라이선스였는지는 남는다
    assert!(st.license.is_some());
}

/// 홈페이지를 잘못 배포해서 주소가 없어지거나(404 not_found) 요청을 못 읽는(400) 건 라이선스 취소가 아니다
#[test]
fn a_server_mistake_does_not_drop_the_lease() {
    for code in ["not_found", "bad_request", "bad_machine", "something_new"] {
        let r = Rig::new(&format!("mistake-{code}"));
        r.activated();
        r.world.lock().check_in_error =
            Some(Error::Rejected { code: code.into(), message: "없는 주소예요.".into() });
        let st = r.acc.check_in();
        assert!(st.licensed, "{code}: still licensed");
        assert!(st.license.is_some() && st.problem.is_none(), "{code}: {:?}", st.problem);
        assert!(st.offline.is_some(), "{code}: shown as not confirmed");
        r.acc.require().unwrap();
        // 서버가 돌아오면 평소대로
        r.world.lock().check_in_error = None;
        let st = r.acc.check_in();
        assert!(st.licensed && st.offline.is_none());
    }
}

/// 로그인이 정말 끝났으면 JWT를 받는 단계에서 걸린다 (an_expired_session_signs_out)
#[test]
fn the_licence_api_refusing_a_fresh_token_is_not_a_sign_out() {
    let r = Rig::new("api-401");
    r.activated();
    r.world.lock().check_in_error = Some(Error::Unauthorized("로그인이 필요해요.".into()));
    let st = r.acc.check_in();
    assert_eq!(st.email.as_deref(), Some("a@example.com"), "still signed in");
    assert!(st.licensed);
    assert!(st.offline.is_some());
    r.acc.require().unwrap();
}

#[test]
fn released_from_another_pc() {
    let r = Rig::new("remote-release");
    r.activated();
    r.world.lock().activated = None;
    let st = r.acc.check_in();
    assert!(!st.licensed);
    assert!(st.problem.unwrap().contains("해제했어요"));
    assert_eq!(st.license, None);
}

#[test]
fn sign_in_on_a_registered_pc_needs_no_key() {
    let r = Rig::new("relogin");
    r.activated();
    r.acc.sign_out();
    let st = r.acc.status();
    assert_eq!(st.email, None);
    assert_eq!(st.last_email.as_deref(), Some("a@example.com"));
    assert!(!st.licensed && st.license.is_none());
    assert!(r.acc.sign_in("a@example.com", "nope").unwrap_err().contains("맞지 않아요"));
    assert!(r.acc.sign_in("a@example.com", "password-1").unwrap().licensed);
}

#[test]
fn an_expired_session_signs_out() {
    let r = Rig::new("session");
    r.activated();
    r.world.lock().session_valid = false;
    // JWT를 아직 들고 있으니 15분이 지나야 다시 받는다
    r.advance(16 * 60);
    let st = r.acc.check_in();
    assert_eq!(st.email, None);
    assert!(!st.licensed);
}

#[test]
fn turning_the_clock_back_does_not_extend_the_lease() {
    let r = Rig::new("clock");
    r.activated();
    r.offline(true);
    r.advance(10 * DAY);
    r.acc.require().unwrap();
    // 10일 쓴 다음 시계를 9일 되돌려서 유예를 늘리려 하면
    r.clock.fetch_sub(9 * DAY, Ordering::Relaxed);
    assert!(r.acc.require().unwrap_err().contains("시계"));
    // 임대보다 이른 시각도 안 된다
    r.clock.store(T0 - 3 * DAY, Ordering::Relaxed);
    assert!(r.acc.require().is_err());
}

#[test]
fn edited_lease_is_rejected() {
    let r = Rig::new("tamper");
    r.activated();
    let text = std::fs::read_to_string(&r.file).unwrap();
    let mut a: Account = serde_json::from_str(&text).unwrap();
    let lease = a.lease.clone().unwrap();
    let (body, sig) = lease.split_once('.').unwrap();
    let json = String::from_utf8(URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap();
    let longer = json.replace(&format!("\"exp\":{}", T0 + 14 * DAY), &format!("\"exp\":{}", T0 + 400 * DAY));
    a.lease = Some(format!("{}.{sig}", URL_SAFE_NO_PAD.encode(longer)));
    std::fs::write(&r.file, serde_json::to_string(&a).unwrap()).unwrap();
    let again = Rig::open(&r.file, &r.clock, &r.offline, &r.world);
    assert!(!again.status().licensed);
    assert!(again.require().unwrap_err().contains("손상"));
}

#[test]
fn releasing_needs_the_server() {
    let r = Rig::new("deactivate");
    r.activated();
    r.offline(true);
    assert!(r.acc.deactivate().unwrap_err().contains("연결하지 못했어요"));
    assert!(r.acc.status().licensed);
    r.offline(false);
    let st = r.acc.deactivate().unwrap();
    assert!(!st.licensed && st.license.is_none() && st.activation_id.is_none());
    assert_eq!(r.world.lock().activated, None);
}

#[test]
fn old_placeholder_account_file_starts_signed_out() {
    let r = Rig::new("legacy");
    std::fs::write(&r.file, r#"{"email":"dev@orvit.local","signed_in_at":1,"license":{"key":"DEV0-0000-0000-0000","edition":"개발용 임시 라이선스","activated_at":1}}"#).unwrap();
    let a = Rig::open(&r.file, &r.clock, &r.offline, &r.world);
    let st = a.status();
    assert_eq!(st.email, None);
    assert!(!st.licensed);
}

/// 진짜 Neon Auth와 로컬 라이선스 서버로 끝까지 돌린다. 평소 cargo test에서는 빠진다.
/// 홈페이지 저장소에서 `npm run dev`, `npm run license -- create`로 키를 만든 뒤:
/// ORVIT_E2E_KEY=<키> cargo test -p orvit-app real_servers -- --ignored --nocapture
#[test]
#[ignore]
fn real_servers_end_to_end() {
    let key = std::env::var("ORVIT_E2E_KEY").expect("ORVIT_E2E_KEY에 테스트 키를 넣어 주세요");
    let dir = std::env::temp_dir().join(format!("orvit-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = "Orvit Protocol/e2e-test";
    CredentialStore::new(target).clear();
    let acc = Arc::new(Accounts::with(
        dir.join("account.json"),
        Box::new(CredentialStore::new(target)),
        Box::new(Http::from_env()),
        Machine::detect(&dir),
        lease::PUBLIC_KEY,
        Box::new(unix_now),
    ));
    let email = format!("orvit-e2e-{}@example.com", unix_now());
    let pw = "e2e-Password-123";

    let st = acc.sign_up(&email, pw).unwrap();
    println!("가입: {email}");
    assert_eq!(st.email.as_deref(), Some(email.as_str()));
    assert!(!st.licensed);
    assert!(CredentialStore::new(target).get().unwrap().contains("session_token="));
    assert!(acc.licenses().unwrap().is_empty());

    let st = acc.activate(&key).unwrap();
    println!("등록: {:?} valid_until={:?}", st.license.as_ref().map(|l| (&l.key_hint, l.seats)), st.valid_until);
    assert!(st.licensed, "{st:?}");
    acc.require().unwrap();
    let st = acc.check_in();
    assert!(st.licensed && st.offline.is_none(), "{st:?}");
    assert_eq!(acc.licenses().unwrap()[0].activations.len(), 1);

    // 로그아웃하고 다시 로그인하면 이 PC는 키 없이 바로 쓸 수 있다
    acc.sign_out();
    assert!(acc.require().is_err());
    assert!(CredentialStore::new(target).get().is_none());
    assert!(acc.sign_in(&email, "wrong-password-1").unwrap_err().contains("맞지 않아요"));
    let st = acc.sign_in(&email, pw).unwrap();
    assert!(st.licensed, "{st:?}");
    println!("다시 로그인: 키 없이 사용 중");

    let st = acc.deactivate().unwrap();
    assert!(!st.licensed && st.activation_id.is_none());
    assert!(acc.licenses().unwrap()[0].activations.is_empty());
    println!("해제함");

    // 계정에 남은 라이선스로 키 없이 다시 등록, 그리고 다시 해제
    let id = acc.licenses().unwrap()[0].id.clone();
    assert!(acc.activate_owned(&id).unwrap().licensed);
    acc.deactivate().unwrap();
    acc.sign_out();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sign_up_waits_for_the_emailed_code() {
    let r = Rig::new("verify");
    r.world.lock().verify_required = true;
    let s = r.acc.sign_up("a@example.com", "password-1").unwrap();
    assert_eq!(s.verify_email.as_deref(), Some("a@example.com"));
    assert!(s.email.is_none());
    assert!(r.acc.verify_email("12345").unwrap_err().contains("6자리"));
    assert!(r.acc.verify_email("000000").unwrap_err().contains("코드가 맞지"));
    r.acc.resend_code().unwrap();
    // 메일에서 복사하면 띄어쓰기가 섞여 온다
    let s = r.acc.verify_email("123 456").unwrap();
    assert_eq!(s.email.as_deref(), Some("a@example.com"));
    assert!(s.verify_email.is_none());
}

#[test]
fn unverified_sign_in_sends_a_new_code() {
    let r = Rig::new("verify-login");
    r.world.lock().verify_required = true;
    let s = r.acc.sign_in("a@example.com", "password-1").unwrap();
    assert_eq!(s.verify_email.as_deref(), Some("a@example.com"));
    assert!(s.email.is_none());
    assert_eq!(r.world.lock().codes_sent, 1);
    // 코드 칸을 닫으면 코드를 넣을 수 없다
    assert!(r.acc.cancel_verify().verify_email.is_none());
    assert!(r.acc.verify_email("123456").is_err());
}
