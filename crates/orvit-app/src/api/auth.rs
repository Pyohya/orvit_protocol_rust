//! Bearer 토큰. 데이터 폴더의 `agent-api.token`에 두고, 없으면 처음 열 때 만든다.
//! 토큰 값은 로그에 남기지 않는다(경로만).

use std::path::Path;

pub fn ensure_token(path: &Path) -> Result<String, String> {
    if let Ok(text) = std::fs::read_to_string(path) {
        let t = text.trim();
        if t.len() >= 32 {
            return Ok(t.to_string());
        }
        tracing::warn!("토큰 파일이 비어 있거나 너무 짧아서 새로 만들어요: {}", path.display());
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("토큰을 만들지 못했어요: {e}"))?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = path.with_extension("token.tmp");
    std::fs::write(&tmp, format!("{token}\n"))
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| format!("토큰 파일을 쓰지 못했어요 ({}): {e}", path.display()))?;
    tracing::info!("로컬 API 토큰 파일을 만들었어요: {}", path.display());
    Ok(token)
}

/// `Authorization: Bearer <token>`의 토큰
pub fn bearer(header: Option<&str>) -> Option<&str> {
    let h = header?.trim();
    let (scheme, rest) = h.split_once(char::is_whitespace)?;
    scheme.eq_ignore_ascii_case("bearer").then(|| rest.trim()).filter(|t| !t.is_empty())
}

/// 길이가 같으면 끝까지 비교한다(타이밍으로 앞부분이 새지 않게).
pub fn token_eq(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bearer_and_compares() {
        assert_eq!(bearer(Some("Bearer abc")), Some("abc"));
        assert_eq!(bearer(Some("bearer   abc  ")), Some("abc"));
        assert_eq!(bearer(Some("Basic abc")), None);
        assert_eq!(bearer(Some("Bearer")), None);
        assert_eq!(bearer(None), None);
        assert!(token_eq("abcd", "abcd"));
        assert!(!token_eq("abce", "abcd"));
        assert!(!token_eq("abc", "abcd"));
    }

    #[test]
    fn creates_and_reuses_token_file() {
        let dir = std::env::temp_dir().join(format!("orvit-token-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent-api.token");
        let _ = std::fs::remove_file(&path);
        let a = ensure_token(&path).unwrap();
        assert_eq!(a.len(), 64);
        assert_eq!(ensure_token(&path).unwrap(), a);
        let _ = std::fs::remove_dir_all(dir);
    }
}
