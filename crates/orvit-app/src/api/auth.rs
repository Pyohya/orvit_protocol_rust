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
    let token = write_new(path)?;
    tracing::info!("로컬 API 토큰 파일을 만들었어요: {}", path.display());
    Ok(token)
}

/// 새 토큰으로 바꾼다. 예전 토큰을 쓰던 스크립트는 다시 읽어야 한다(CLI와 MCP는 매번 파일을 읽는다).
pub fn rotate_token(path: &Path) -> Result<String, String> {
    let token = write_new(path)?;
    tracing::info!("로컬 API 토큰을 새로 만들었어요: {}", path.display());
    Ok(token)
}

/// orv_ 뒤에 Crockford base32 24자(120비트)를 4자씩 끊는다. 0/O, 1/I/L이 헷갈리지 않는 글자만 쓴다.
pub fn new_token() -> Result<String, String> {
    const ABC: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut bytes = [0u8; 15];
    getrandom::fill(&mut bytes).map_err(|e| format!("토큰을 만들지 못했어요: {e}"))?;
    let mut bits: u32 = 0;
    let mut n = 0;
    let mut chars = String::with_capacity(24);
    for b in bytes {
        bits = (bits << 8) | b as u32;
        n += 8;
        while n >= 5 {
            n -= 5;
            chars.push(ABC[((bits >> n) & 31) as usize] as char);
        }
    }
    let groups: Vec<&str> = (0..6).map(|i| &chars[i * 4..i * 4 + 4]).collect();
    Ok(format!("orv_{}", groups.join("-")))
}

fn write_new(path: &Path) -> Result<String, String> {
    let token = new_token()?;
    let tmp = path.with_extension("token.tmp");
    std::fs::write(&tmp, format!("{token}
"))
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| format!("토큰 파일을 쓰지 못했어요 ({}): {e}", path.display()))?;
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
        assert!(a.starts_with("orv_") && a.len() == 33, "{a}");
        assert!(a[4..].chars().all(|c| c == '-' || "0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(c)));
        assert_eq!(ensure_token(&path).unwrap(), a);
        let b = rotate_token(&path).unwrap();
        assert_ne!(a, b);
        assert_eq!(ensure_token(&path).unwrap(), b);
        let _ = std::fs::remove_dir_all(dir);
    }
}
