//! 업데이트 확인. 켜 둔 동안 6시간마다 릴리스 주소를 읽어서 지금보다 새 버전이 있는지 본다.
//! 결과는 데이터 폴더의 update.json에 남겨 두고, CLI는 이 파일만 보고 한 줄 알려 준다.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use orvit_core::config::{self, UpdateSettings};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::account::SITE_URL;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const INTERVAL: Duration = Duration::from_secs(6 * 3600);
const FILE: &str = "update.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    pub version: String,
    /// 릴리스 노트 페이지
    pub url: String,
    pub notes: String,
    pub published_at: Option<String>,
    /// Windows용 zip이나 exe가 있으면 그 주소
    pub download_url: Option<String>,
}

impl Release {
    /// 매니페스트의 "/download" 같은 경로를 매니페스트를 받은 호스트에 붙인다
    fn resolve(mut self, feed: &str) -> Self {
        self.url = absolute(feed, &self.url);
        self.download_url = self.download_url.map(|u| absolute(feed, &u));
        self
    }

    /// 화면의 "받기"와 "릴리스 노트"는 이 주소를 Windows에 넘겨 연다. 웹 주소가 아니면(파일 경로,
    /// 네트워크 공유) 프로그램이 실행될 수 있어서 받지 않는다
    fn checked(self) -> Result<Self, String> {
        let web = |u: &str| u.starts_with("https://") || u.starts_with("http://");
        if !web(&self.url) || self.download_url.as_deref().is_some_and(|u| !web(u)) {
            return Err("릴리스 정보의 주소가 웹 주소가 아니에요".into());
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Cache {
    /// unix 초
    checked_at: u64,
    latest: Option<Release>,
    error: Option<String>,
    /// "이 버전 건너뛰기"로 숨긴 버전
    skipped: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    pub latest: Option<Release>,
    /// 새 버전이 있음 (건너뛴 버전이어도 true)
    pub available: bool,
    /// 사용자가 이 버전을 건너뛰었음. 사이드바에는 안 보인다
    pub skipped: bool,
    pub checked_at: Option<u64>,
    pub checking: bool,
    pub error: Option<String>,
}

pub struct Updater {
    file: PathBuf,
    settings_file: PathBuf,
    cache: Mutex<Cache>,
    checking: AtomicBool,
}

impl Updater {
    pub fn new(data: &Path, settings_file: &Path) -> Arc<Self> {
        let file = data.join(FILE);
        let mut cache = config::load_json::<Cache>(&file).unwrap_or_default();
        cache.latest = cache.latest.and_then(|r| r.checked().ok());
        Arc::new(Self { file, settings_file: settings_file.to_path_buf(), cache: Mutex::new(cache), checking: AtomicBool::new(false) })
    }

    fn settings(&self) -> UpdateSettings {
        config::load_json::<config::Settings>(&self.settings_file).map(|s| s.update).unwrap_or_default()
    }

    pub fn status(&self) -> UpdateStatus {
        let c = self.cache.lock();
        let available = c.latest.as_ref().is_some_and(|r| newer(&r.version, CURRENT));
        UpdateStatus {
            current: CURRENT.into(),
            available,
            skipped: available && c.latest.as_ref().map(|r| &r.version) == c.skipped.as_ref(),
            latest: c.latest.clone(),
            checked_at: (c.checked_at > 0).then_some(c.checked_at),
            checking: self.checking.load(Ordering::Relaxed),
            error: c.error.clone(),
        }
    }

    /// 지금 확인. 네트워크를 기다리므로 UI 스레드에서 부르지 않는다.
    pub fn check(&self) -> UpdateStatus {
        if self.checking.swap(true, Ordering::Relaxed) {
            return self.status();
        }
        let feed = feed_url(&self.settings().feed_url);
        let result = fetch(&feed);
        {
            let mut c = self.cache.lock();
            c.checked_at = now();
            match result {
                Ok(r) => {
                    if newer(&r.version, CURRENT) && c.latest.as_ref().map(|l| &l.version) != Some(&r.version) {
                        tracing::info!("새 버전이 있어요: {CURRENT} -> {}", r.version);
                    }
                    c.latest = Some(r);
                    c.error = None;
                }
                Err(e) => {
                    tracing::debug!("업데이트를 확인하지 못했어요: {e}");
                    c.error = Some(e);
                }
            }
            let _ = config::save_json(&self.file, &*c);
        }
        self.checking.store(false, Ordering::Relaxed);
        self.status()
    }

    pub fn skip(&self, version: Option<String>) -> UpdateStatus {
        {
            let mut c = self.cache.lock();
            c.skipped = version;
            let _ = config::save_json(&self.file, &*c);
        }
        self.status()
    }

    /// 자동 확인 스레드. 확인이 끝날 때마다 `notify`를 부른다.
    pub fn spawn(self: &Arc<Self>, notify: impl Fn(UpdateStatus) + Send + 'static) {
        let me = self.clone();
        let _ = std::thread::Builder::new().name("orvit-update".into()).spawn(move || {
            // 시작 직후엔 장비 연결이 먼저라 조금 기다린다
            std::thread::sleep(Duration::from_secs(5));
            loop {
                let due = {
                    let c = me.cache.lock();
                    now().saturating_sub(c.checked_at) >= INTERVAL.as_secs()
                };
                if due && me.settings().auto_check {
                    notify(me.check());
                }
                std::thread::sleep(Duration::from_secs(600));
            }
        });
    }
}

/// CLI가 명령 끝에 붙이는 한 줄. 캐시만 보고 네트워크는 안 쓴다.
pub fn cli_notice(data: &Path) -> Option<String> {
    let c = config::load_json::<Cache>(&data.join(FILE)).ok()?;
    let r = c.latest?;
    if !newer(&r.version, CURRENT) || c.skipped.as_deref() == Some(r.version.as_str()) {
        return None;
    }
    Some(format!("새 버전이 있어요: {CURRENT} -> {}  {}", r.version, r.download_url.as_deref().unwrap_or(&r.url)))
}

/// 설정의 업데이트 주소. 비어 있으면 홈페이지가 releases.ts로 만드는 /latest.json
fn feed_url(saved: &str) -> String {
    match saved.trim() {
        "" => format!("{SITE_URL}/latest.json"),
        s => s.to_string(),
    }
}

fn fetch(feed: &str) -> Result<Release, String> {
    let res = crate::net::get(feed, &[("Accept", "application/vnd.github+json, application/json")], Duration::from_secs(10))?;
    match res.status {
        200 => parse_release(&res.body).and_then(|r| r.resolve(feed).checked()),
        404 => Err("릴리스를 찾지 못했어요 (404)".into()),
        403 | 429 => Err(format!("잠시 뒤에 다시 확인해 주세요 ({})", res.status)),
        s => Err(format!("업데이트 서버가 {s}을(를) 돌려줬어요")),
    }
}

/// GitHub 릴리스 API 응답이나 간단한 매니페스트({version, url, notes, download_url})를 읽는다.
pub fn parse_release(body: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("릴리스 정보를 읽지 못했어요: {e}"))?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let version = s("tag_name").or_else(|| s("version")).ok_or("릴리스 정보에 버전이 없어요")?;
    // 설치 파일(.msi)을 먼저, 없으면 .exe, .zip
    let download_url = s("download_url").or_else(|| {
        let assets = v.get("assets")?.as_array()?;
        ["msi", "exe", "zip"].iter().find_map(|ext| {
            assets.iter().find_map(|a| {
                let name = a.get("name")?.as_str()?.to_ascii_lowercase();
                name.ends_with(&format!(".{ext}")).then(|| a.get("browser_download_url")?.as_str().map(str::to_string))?
            })
        })
    });
    Ok(Release {
        version: version.trim().trim_start_matches(['v', 'V']).to_string(),
        url: s("html_url").or_else(|| s("url")).unwrap_or_default(),
        notes: s("body").or_else(|| s("notes")).unwrap_or_default(),
        published_at: s("published_at"),
        download_url,
    })
}

/// "/download" 같은 경로를 base 주소의 호스트에 붙인다. 완전한 주소는 그대로
fn absolute(base: &str, href: &str) -> String {
    if !href.starts_with('/') || href.starts_with("//") {
        return href.to_string();
    }
    let Some(i) = base.find("://") else { return href.to_string() };
    let host_end = base[i + 3..].find(['/', '?', '#']).map_or(base.len(), |j| i + 3 + j);
    format!("{}{href}", &base[..host_end])
}

/// a가 b보다 새 버전이면 true. 1.2.3과 1.2.3-beta 같은 형식만 본다.
pub fn newer(a: &str, b: &str) -> bool {
    fn parse(v: &str) -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match v.split_once(['-', '+']) {
            Some((c, _)) => (c, v.contains('-')),
            None => (v, false),
        };
        let mut n: Vec<u64> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        n.resize(3, 0);
        (n, pre)
    }
    let (na, pa) = parse(a);
    let (nb, pb) = parse(b);
    match na.cmp(&nb) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        // 같은 숫자면 정식이 프리릴리스보다 새것
        std::cmp::Ordering::Equal => !pa && pb,
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("1.0.1", "1.0.0"));
        assert!(newer("v1.1.0", "1.0.9"));
        assert!(newer("2.0", "1.9.9"));
        assert!(newer("1.0.0", "1.0.0-beta.2"));
        assert!(!newer("1.0.0-beta.2", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("0.9.0", "1.0.0"));
    }

    #[test]
    fn reads_github_release_and_manifest() {
        let gh = r#"{"tag_name":"v1.2.0","html_url":"https://github.com/o/r/releases/tag/v1.2.0","body":"- 고친 것",
            "published_at":"2026-11-01T00:00:00Z","assets":[{"name":"orvit.pdb","browser_download_url":"x"},
            {"name":"OrvitProtocol-1.2.0.zip","browser_download_url":"https://example.com/o.zip"},
            {"name":"OrvitProtocol-1.2.0-x64.msi","browser_download_url":"https://example.com/o.msi"}]}"#;
        let r = parse_release(gh).unwrap();
        assert_eq!(r.version, "1.2.0");
        assert_eq!(r.download_url.as_deref(), Some("https://example.com/o.msi"));
        assert_eq!(r.notes, "- 고친 것");

        let m = parse_release(r#"{"version":"1.3.0","url":"https://orvit.app/releases","download_url":"https://orvit.app/d.zip"}"#).unwrap();
        assert_eq!(m.version, "1.3.0");
        assert_eq!(m.url, "https://orvit.app/releases");
        assert!(parse_release(r#"{"name":"no version"}"#).is_err());
    }

    #[test]
    fn site_manifest_offers_newer_version() {
        // 홈페이지 /latest.json이 내는 모양 그대로
        let body = r#"{"version":"1.0.2","url":"/download#releases","download_url":"/download/OrvitProtocol-1.0.2-x64.msi",
            "notes":"가입하면 메일로 받은 6자리 코드로 이메일을 확인해요.\n빈 화면에 새 그림을 넣었어요.","published_at":"2026-11-01"}"#;
        let r = parse_release(body).unwrap().resolve("https://orvit-protocol-web.vercel.app/latest.json");
        assert_eq!(r.url, "https://orvit-protocol-web.vercel.app/download#releases");
        assert_eq!(r.download_url.as_deref(), Some("https://orvit-protocol-web.vercel.app/download/OrvitProtocol-1.0.2-x64.msi"));
        assert_eq!(r.published_at.as_deref(), Some("2026-11-01"));
        assert!(newer(&r.version, "1.0.1"));
        assert!(!newer(&r.version, "1.0.2"));
    }

    /// "받기"는 이 주소를 Windows에 그대로 넘겨 연다. 웹 주소가 아니면(실행 파일 경로, 네트워크 공유)
    /// 프로그램이 실행될 수 있으니 릴리스로 받아들이지 않는다.
    #[test]
    fn only_web_addresses_are_offered() {
        let feed = "https://orvit-protocol-web.vercel.app/latest.json";
        for bad in ["C:/Windows/System32/calc.exe", "file:///C:/Windows/System32/calc.exe", "calc.exe", "//evil.example/x.msi"] {
            let body = format!(r#"{{"version":"9.9.9","url":"/download","download_url":"{bad}"}}"#);
            assert!(parse_release(&body).and_then(|r| r.resolve(feed).checked()).is_err(), "download {bad}");
            let body = format!(r#"{{"version":"9.9.9","url":"{bad}"}}"#);
            assert!(parse_release(&body).and_then(|r| r.resolve(feed).checked()).is_err(), "page {bad}");
        }
        let ok = parse_release(r#"{"version":"9.9.9","url":"/download","download_url":"/download/x.msi"}"#).unwrap();
        assert!(ok.resolve(feed).checked().is_ok());
    }

    #[test]
    fn empty_feed_reads_the_site() {
        assert_eq!(feed_url(" "), format!("{SITE_URL}/latest.json"));
        assert_eq!(feed_url("https://example.com/feed.json"), "https://example.com/feed.json");
        assert_eq!(absolute("http://localhost:4321", "/download"), "http://localhost:4321/download");
        // GitHub 응답처럼 완전한 주소는 그대로
        assert_eq!(absolute("https://api.github.com/repos/o/r/releases/latest", "https://github.com/o/r"), "https://github.com/o/r");
        assert_eq!(absolute("https://a.com/latest.json", ""), "");
    }
}
