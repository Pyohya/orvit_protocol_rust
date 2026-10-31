//! 서버 호출. 로그인은 Neon Auth에 바로 하고(비밀번호는 Neon이 보관), 라이선스는 홈페이지의 /api에
//! Neon Auth JWT를 들고 간다. DB 접속 정보는 앱에 없다.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::machine::Machine;
use crate::net;

/// Neon Auth (Better Auth). 공개 주소라 앱에 들어가도 된다
const AUTH_URL: &str = "https://ep-steep-night-aoprcgna.neonauth.c-2.ap-southeast-1.aws.neon.tech/neondb/auth";
/// 홈페이지. 라이선스 API는 그 아래 /api, 비밀번호 찾기와 웹 계정 화면도 여기에 있다.
/// 디버그 빌드는 홈페이지 개발 서버(npm run dev). 도메인을 바꾸면 ORVIT_SITE를 넣고 빌드한다
pub const SITE_URL: &str = match option_env!("ORVIT_SITE") {
    Some(u) => u,
    None if cfg!(debug_assertions) => "http://localhost:4321",
    None => "https://orvit-protocol-web.vercel.app",
};
/// Neon Auth는 로그인과 가입에 허용된 Origin 헤더를 요구한다. 허용 목록(Neon 콘솔 Auth > Domains)에는
/// localhost와 홈페이지 주소가 있다. 도메인을 바꾸면 거기에도 넣어야 한다
const AUTH_ORIGIN: &str = if cfg!(debug_assertions) { "http://localhost" } else { SITE_URL };
const TIMEOUT: Duration = Duration::from_secs(15);
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 가입이나 로그인이 메일 인증을 기다린다 (Neon Auth의 Verify at Sign-up이 켜져 있을 때)
pub const NEEDS_VERIFICATION: &str = "needs_verification";
/// 메일 인증은 됐지만 서버가 바로 로그인시켜 주지 않았다
pub const VERIFIED_SIGN_IN: &str = "verified_sign_in";

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// 서버에 닿지 않았다 (네트워크, 5xx). 받아 둔 임대는 그대로 둔다
    Offline(String),
    /// 로그인 세션이 끝났다
    Unauthorized(String),
    /// 서버가 거절했다. code는 홈페이지의 src/server/licenses.ts의 것
    Rejected { code: String, message: String },
}

impl Error {
    pub fn message(&self) -> String {
        match self {
            Error::Offline(e) => format!("서버에 연결하지 못했어요. 인터넷 연결을 확인해 주세요. ({e})"),
            Error::Unauthorized(m) | Error::Rejected { message: m, .. } => m.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    /// 세션 쿠키 한 쌍 ("이름=값"). 자격 증명 관리자에 둔다
    pub cookie: String,
    pub user_id: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivationView {
    pub id: String,
    pub machine_name: String,
    pub activated_at: u64,
    pub last_seen_at: u64,
    pub this_machine: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LicenseView {
    pub id: String,
    pub key_hint: String,
    pub plan: String,
    pub seats: u32,
    pub status: String,
    pub expires_at: Option<u64>,
    pub activations: Vec<ActivationView>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Granted {
    pub lease: String,
    pub activation_id: String,
    pub license: LicenseView,
}

#[derive(Clone, Copy)]
pub enum By<'a> {
    Key(&'a str),
    License(&'a str),
}

pub trait Remote: Send + Sync {
    fn sign_up(&self, email: &str, password: &str) -> Result<Session, Error>;
    fn sign_in(&self, email: &str, password: &str) -> Result<Session, Error>;
    /// 가입 확인 코드(6자리)를 메일로 다시 보낸다
    fn send_code(&self, email: &str) -> Result<(), Error>;
    /// 메일로 받은 코드로 가입을 마치고 로그인한다
    fn verify(&self, email: &str, code: &str) -> Result<Session, Error>;
    /// 서버 쪽 세션도 끝낸다. 실패해도 상관없다
    fn sign_out(&self, cookie: &str);
    /// 세션 쿠키로 15분짜리 JWT를 받는다
    fn token(&self, cookie: &str) -> Result<String, Error>;
    fn licenses(&self, jwt: &str, m: &Machine) -> Result<Vec<LicenseView>, Error>;
    fn activate(&self, jwt: &str, by: By<'_>, m: &Machine) -> Result<Granted, Error>;
    fn check_in(&self, jwt: &str, m: &Machine) -> Result<Granted, Error>;
    fn release(&self, jwt: &str, activation_id: &str, m: &Machine) -> Result<(), Error>;
}

pub struct Http {
    auth: String,
    origin: String,
    api: String,
}

impl Http {
    /// 개발할 때는 ORVIT_AUTH_URL, ORVIT_AUTH_ORIGIN, ORVIT_LICENSE_API 환경 변수로 바꿀 수 있다
    pub fn from_env() -> Self {
        let var =
            |k: &str, d: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| d.to_string());
        Self {
            auth: var("ORVIT_AUTH_URL", AUTH_URL).trim_end_matches('/').to_string(),
            origin: var("ORVIT_AUTH_ORIGIN", AUTH_ORIGIN),
            api: var("ORVIT_LICENSE_API", &format!("{SITE_URL}/api")).trim_end_matches('/').to_string(),
        }
    }

    fn auth_call(&self, path: &str, body: Value, cookie: Option<&str>) -> Result<net::Response, Error> {
        let url = format!("{}/{path}", self.auth);
        let mut headers = vec![("Content-Type", "application/json"), ("Origin", self.origin.as_str())];
        if let Some(c) = cookie {
            headers.push(("Cookie", c));
        }
        net::request("POST", &url, &headers, Some(body.to_string().as_bytes()), TIMEOUT).map_err(Error::Offline)
    }

    fn session(&self, res: net::Response) -> Result<Session, Error> {
        if res.status != 200 {
            return Err(auth_error(&res));
        }
        let v: Value =
            serde_json::from_str(&res.body).map_err(|_| Error::Offline("로그인 서버 응답을 읽지 못했어요".into()))?;
        let cookie = session_cookie(&res).ok_or_else(|| Error::Rejected {
            // 가입 확인을 켜 두면 세션 없이 돌아오고 Neon Auth가 코드를 메일로 보낸다
            code: NEEDS_VERIFICATION.into(),
            message: "메일로 보낸 6자리 코드를 넣어 주세요.".into(),
        })?;
        let user = &v["user"];
        Ok(Session {
            cookie,
            user_id: user["id"].as_str().unwrap_or_default().to_string(),
            email: user["email"].as_str().unwrap_or_default().to_string(),
        })
    }

    fn api_call(&self, method: &str, path: &str, jwt: &str, body: Option<Value>) -> Result<Value, Error> {
        if self.api.is_empty() {
            return Err(Error::Offline("라이선스 서버 주소가 설정되지 않은 빌드예요".into()));
        }
        let url = format!("{}{path}", self.api);
        let auth = format!("Bearer {jwt}");
        let headers = [("Content-Type", "application/json"), ("Authorization", auth.as_str())];
        let body = body.map(|b| b.to_string());
        let res = net::request(method, &url, &headers, body.as_deref().map(str::as_bytes), TIMEOUT)
            .map_err(Error::Offline)?;
        let v: Value = serde_json::from_str(&res.body).unwrap_or(Value::Null);
        let message = v["message"].as_str().map(str::to_string);
        match res.status {
            200..=299 => Ok(v),
            401 => Err(Error::Unauthorized(message.unwrap_or_else(|| "다시 로그인해 주세요.".into()))),
            s if s >= 500 || message.is_none() => Err(Error::Offline(format!("라이선스 서버 {s}"))),
            _ => Err(Error::Rejected {
                code: v["code"].as_str().unwrap_or_default().to_string(),
                message: message.unwrap_or_default(),
            }),
        }
    }
}

fn machine_body(m: &Machine) -> Value {
    json!({ "machine_id": m.id, "machine_name": m.name, "app_version": VERSION })
}

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, Error> {
    serde_json::from_value(v).map_err(|e| Error::Offline(format!("라이선스 서버 응답을 읽지 못했어요: {e}")))
}

/// Set-Cookie 중 세션 토큰 ("__Secure-neon-auth.session_token=…")만 "이름=값"으로
fn session_cookie(res: &net::Response) -> Option<String> {
    res.header_all("set-cookie").find_map(|c| {
        let pair = c.split(';').next()?.trim();
        let (name, value) = pair.split_once('=')?;
        (name.ends_with("session_token") && !value.is_empty()).then(|| pair.to_string())
    })
}

/// Better Auth 오류 코드를 화면 문구로
fn auth_error(res: &net::Response) -> Error {
    if res.status >= 500 {
        return Error::Offline(format!("로그인 서버 {}", res.status));
    }
    let v: Value = serde_json::from_str(&res.body).unwrap_or(Value::Null);
    let code = v["code"].as_str().unwrap_or_default().to_string();
    let message = match (res.status, code.as_str()) {
        (429, _) => "시도가 너무 많아요. 잠시 뒤에 다시 해 주세요.",
        (_, "INVALID_EMAIL_OR_PASSWORD") => "이메일이나 비밀번호가 맞지 않아요.",
        (_, c) if c.starts_with("USER_ALREADY_EXISTS") => "이미 가입한 이메일이에요. 로그인해 주세요.",
        (_, "PASSWORD_TOO_SHORT") => "비밀번호는 8자 이상이어야 해요.",
        (_, "PASSWORD_TOO_LONG") => "비밀번호가 너무 길어요.",
        (_, "INVALID_EMAIL") => "이메일 형식이 맞지 않아요.",
        (_, "EMAIL_NOT_VERIFIED") => "메일함에서 가입 확인을 먼저 해 주세요.",
        (_, "INVALID_OTP") => "코드가 맞지 않아요. 메일의 6자리 코드를 다시 확인해 주세요.",
        (_, "OTP_EXPIRED") => "코드가 만료됐어요. 새 코드를 받아 주세요.",
        (_, "TOO_MANY_ATTEMPTS") => "코드를 너무 많이 틀렸어요. 새 코드를 받아 주세요.",
        (_, "BANNED_USER") => "이용이 정지된 계정이에요.",
        (_, "INVALID_ORIGIN" | "MISSING_OR_NULL_ORIGIN") => {
            "로그인 서버가 이 앱을 허용하지 않아요. (Neon Auth 허용 도메인 설정)"
        }
        _ => "",
    };
    let message = if message.is_empty() {
        format!("로그인하지 못했어요. ({} {code})", res.status)
    } else {
        message.to_string()
    };
    Error::Rejected { code, message }
}

impl Remote for Http {
    fn sign_up(&self, email: &str, password: &str) -> Result<Session, Error> {
        // Better Auth는 이름이 필수라 이메일 앞부분을 넣는다
        let name = email.split('@').next().unwrap_or(email);
        let res =
            self.auth_call("sign-up/email", json!({ "email": email, "password": password, "name": name }), None)?;
        self.session(res)
    }

    fn sign_in(&self, email: &str, password: &str) -> Result<Session, Error> {
        let res =
            self.auth_call("sign-in/email", json!({ "email": email, "password": password, "rememberMe": true }), None)?;
        self.session(res)
    }

    fn send_code(&self, email: &str) -> Result<(), Error> {
        let res =
            self.auth_call("email-otp/send-verification-otp", json!({ "email": email, "type": "email-verification" }), None)?;
        if res.status != 200 {
            return Err(auth_error(&res));
        }
        Ok(())
    }

    fn verify(&self, email: &str, code: &str) -> Result<Session, Error> {
        let res = self.auth_call("email-otp/verify-email", json!({ "email": email, "otp": code }), None)?;
        if res.status == 200 && session_cookie(&res).is_none() {
            // 인증 뒤 자동 로그인을 꺼 두었으면 세션 없이 돌아온다
            return Err(Error::Rejected {
                code: VERIFIED_SIGN_IN.into(),
                message: "메일을 확인했어요. 로그인해 주세요.".into(),
            });
        }
        self.session(res)
    }

    fn sign_out(&self, cookie: &str) {
        if let Err(e) = self.auth_call("sign-out", json!({}), Some(cookie)) {
            tracing::debug!("로그아웃을 서버에 알리지 못했어요: {}", e.message());
        }
    }

    fn token(&self, cookie: &str) -> Result<String, Error> {
        let res = net::get(&format!("{}/token", self.auth), &[("Cookie", cookie)], TIMEOUT).map_err(Error::Offline)?;
        match res.status {
            200 => serde_json::from_str::<Value>(&res.body)
                .ok()
                .and_then(|v| v["token"].as_str().map(str::to_string))
                .ok_or_else(|| Error::Offline("로그인 서버 응답을 읽지 못했어요".into())),
            401 | 403 => Err(Error::Unauthorized("로그인이 만료됐어요. 다시 로그인해 주세요.".into())),
            _ => Err(auth_error(&res)),
        }
    }

    fn licenses(&self, jwt: &str, m: &Machine) -> Result<Vec<LicenseView>, Error> {
        let v = self.api_call("GET", &format!("/v1/licenses?machine_id={}", m.id), jwt, None)?;
        parse(v["licenses"].clone())
    }

    fn activate(&self, jwt: &str, by: By<'_>, m: &Machine) -> Result<Granted, Error> {
        let mut body = machine_body(m);
        match by {
            By::Key(k) => body["key"] = json!(k),
            By::License(id) => body["license_id"] = json!(id),
        }
        parse(self.api_call("POST", "/v1/activations", jwt, Some(body))?)
    }

    fn check_in(&self, jwt: &str, m: &Machine) -> Result<Granted, Error> {
        parse(self.api_call("POST", "/v1/check-in", jwt, Some(machine_body(m)))?)
    }

    fn release(&self, jwt: &str, activation_id: &str, m: &Machine) -> Result<(), Error> {
        self.api_call("DELETE", &format!("/v1/activations/{activation_id}?machine_id={}", m.id), jwt, None).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn res(status: u16, body: &str, headers: &[(&str, &str)]) -> net::Response {
        net::Response {
            status,
            body: body.into(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    #[test]
    fn picks_the_session_cookie() {
        let r = res(
            200,
            "{}",
            &[
                ("set-cookie", "__Secure-neon-auth.session_data=; Max-Age=0"),
                ("set-cookie", "__Secure-neon-auth.session_token=abc.def%3D; Max-Age=604800; Path=/; HttpOnly; Secure"),
            ],
        );
        assert_eq!(session_cookie(&r).as_deref(), Some("__Secure-neon-auth.session_token=abc.def%3D"));
        assert_eq!(session_cookie(&res(200, "{}", &[("set-cookie", "x.session_token=; Max-Age=0")])), None);
    }

    #[test]
    fn auth_errors_read_in_korean() {
        let e =
            auth_error(&res(401, r#"{"code":"INVALID_EMAIL_OR_PASSWORD","message":"Invalid email or password"}"#, &[]));
        assert_eq!(e.message(), "이메일이나 비밀번호가 맞지 않아요.");
        let e = auth_error(&res(422, r#"{"code":"USER_ALREADY_EXISTS_USE_ANOTHER_EMAIL"}"#, &[]));
        assert!(matches!(&e, Error::Rejected { code, .. } if code == "USER_ALREADY_EXISTS_USE_ANOTHER_EMAIL"));
        assert!(e.message().starts_with("이미 가입한"));
        assert_eq!(auth_error(&res(429, "", &[])).message(), "시도가 너무 많아요. 잠시 뒤에 다시 해 주세요.");
        assert!(matches!(auth_error(&res(502, "", &[])), Error::Offline(_)));
    }
}
