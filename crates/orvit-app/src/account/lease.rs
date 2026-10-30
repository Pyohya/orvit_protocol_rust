//! 서버가 서명한 오프라인 임대(lease) 확인. 형식은 홈페이지 저장소의 src/server/lease.ts와 같다:
//! base64url(JSON) + "." + base64url(Ed25519 서명). 서명 대상은 앞부분 문자열 그대로다.
//! 파일을 고쳐서 기간을 늘리면 서명이 맞지 않아 무효가 된다.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;

/// 홈페이지(Vercel 환경 변수)의 LEASE_PRIVATE_KEY와 짝인 공개 키. 키를 바꾸면(`npm run license -- keygen`)
/// 여기도 바꿔서 다시 빌드해야 하고, 그 전에 받은 임대는 모두 무효가 된다.
pub const PUBLIC_KEY: [u8; 32] = [
    0x62, 0xb6, 0xc6, 0xc3, 0xa1, 0x14, 0xcd, 0x3d, 0x3e, 0xfb, 0xef, 0xec, 0x38, 0x13, 0x9e, 0xc3, 0xf3, 0xdb, 0xbc,
    0xe5, 0x4f, 0x7d, 0x35, 0xf8, 0x88, 0x5d, 0xaa, 0x66, 0x21, 0xce, 0x75, 0x34,
];

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Claims {
    /// 라이선스 id
    pub lid: String,
    /// 이 PC 등록(activation) id
    pub aid: String,
    /// 계정 id
    pub sub: String,
    /// PC id
    pub mid: String,
    pub plan: String,
    pub seats: u32,
    /// 라이선스 만료 (unix 초)
    pub lic_exp: Option<u64>,
    pub iat: u64,
    /// 오프라인으로 이때까지 쓸 수 있다
    pub exp: u64,
}

pub fn verify(key: &[u8; 32], lease: &str) -> Result<Claims, String> {
    let bad = || "라이선스 정보가 손상됐어요. 인터넷에 연결해서 다시 확인해 주세요.".to_string();
    let (body, sig) = lease.split_once('.').ok_or_else(bad)?;
    let sig = URL_SAFE_NO_PAD.decode(sig).map_err(|_| bad())?;
    let sig = Signature::from_slice(&sig).map_err(|_| bad())?;
    let key = VerifyingKey::from_bytes(key).map_err(|_| bad())?;
    key.verify_strict(body.as_bytes(), &sig).map_err(|_| bad())?;
    let json = URL_SAFE_NO_PAD.decode(body).map_err(|_| bad())?;
    serde_json::from_slice(&json).map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 홈페이지의 src/server/lease.ts로 서명한 실제 임대 (시드가 0x07 32개인 테스트 키)
    const NODE_KEY: [u8; 32] = [
        0xea, 0x4a, 0x6c, 0x63, 0xe2, 0x9c, 0x52, 0x0a, 0xbe, 0xf5, 0x50, 0x7b, 0x13, 0x2e, 0xc5, 0xf9, 0x95, 0x47,
        0x76, 0xae, 0xbe, 0xbe, 0x7b, 0x92, 0x42, 0x1e, 0xea, 0x69, 0x14, 0x46, 0xd2, 0x2c,
    ];
    const NODE_LEASE: &str = "eyJ2IjoxLCJsaWQiOiI4ZDBmNWE1Mi02YTQzLTRiMGMtOWE1MS0xZjJjM2Q0ZTVmNjAiLCJhaWQiOiIxYjJjM2Q0ZS01ZjYwLTRhN2ItOGM5ZC0wZTFmMmEzYjRjNWQiLCJzdWIiOiJmZmM0OTUwOS0xOGZlLTQ3ZWYtOGI5MC01YjkzNzgxNzhjODEiLCJtaWQiOiJhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhIiwicGxhbiI6InN0YW5kYXJkIiwic2VhdHMiOjIsImxpY19leHAiOm51bGwsImlhdCI6MTc5MzM1MDAwMCwiZXhwIjoxNzk0NTU5NjAwfQ.9RaHhpeaBR0Ofesg-UiSKYDwA4QlVFvR8xcX1FesXzPHMh4gMXpg_tWRyfojl0DI0sPiJRULC82zFBZAi-6-Dw";

    #[test]
    fn reads_a_lease_signed_by_the_server() {
        let c = verify(&NODE_KEY, NODE_LEASE).unwrap();
        assert_eq!(c.sub, "ffc49509-18fe-47ef-8b90-5b9378178c81");
        assert_eq!(c.mid, "a".repeat(64));
        assert_eq!((c.seats, c.lic_exp, c.exp), (2, None, 1794559600));
    }

    #[test]
    fn rejects_edits_and_other_keys() {
        assert!(verify(&PUBLIC_KEY, NODE_LEASE).is_err());
        let (body, sig) = NODE_LEASE.split_once('.').unwrap();
        // exp를 늘리려고 본문을 바꾸면 서명이 안 맞는다
        let json =
            String::from_utf8(URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap().replace("1794559600", "1894559600");
        let forged = format!("{}.{sig}", URL_SAFE_NO_PAD.encode(json));
        assert!(verify(&NODE_KEY, &forged).is_err());
        assert!(verify(&NODE_KEY, "garbage").is_err());
        assert!(verify(&NODE_KEY, &format!("{body}.AAAA")).is_err());
    }
}
