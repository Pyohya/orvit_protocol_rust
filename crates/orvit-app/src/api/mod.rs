//! 로컬 HTTP API. 스크립트, `orvit status` 같은 원격 명령, `orvit mcp`가 실행 중인 앱을
//! 이걸로 제어한다. 127.0.0.1에만 열고, 데이터 폴더의 토큰 파일로 인증한다.
//! 엔드포인트와 사용법은 `docs/api.md`.

mod auth;
pub mod cli;
mod client;
mod events;
mod host;
mod http;
mod mcp;
mod routes;
mod server;
mod spec;
#[cfg(test)]
mod tests;

pub use host::{Change, HeadlessHost, Host, account_json};
pub use server::{ApiServer, ApiStatus};

pub const API_VERSION: &str = "1";
pub const TOKEN_FILE: &str = "agent-api.token";
pub const DEFAULT_PORT: u16 = 9989;
