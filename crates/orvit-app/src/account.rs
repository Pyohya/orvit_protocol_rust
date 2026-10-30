//! Sign-in and license state, kept in `account.json` in the data folder.
//!
//! Verification is a placeholder: signing in and activating always succeed.
//! TODO: put the real check behind [`sign_in`] and [`activate`] (the old app used Cryptlex)

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::paths::AppPaths;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    /// Set once signed in. No password is ever stored.
    pub email: Option<String>,
    pub signed_in_at: u64,
    pub license: Option<License>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct License {
    pub key: String,
    pub edition: String,
    pub activated_at: u64,
}

impl Account {
    pub fn load(paths: &AppPaths) -> Self {
        orvit_core::config::load_json(&paths.account).unwrap_or_default()
    }

    pub fn save(&self, paths: &AppPaths) {
        if let Err(e) = orvit_core::config::save_json(&paths.account, self) {
            tracing::error!("saving account: {e}");
        }
    }

    pub fn signed_in(&self) -> bool {
        self.email.is_some()
    }

    pub fn licensed(&self) -> bool {
        self.license.is_some()
    }

    pub fn sign_out(&mut self) {
        *self = Account::default();
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Signs in. Placeholder: accepts anything, including empty fields.
pub fn sign_in(account: &mut Account, email: &str, _password: &str) -> Result<(), String> {
    let email = email.trim();
    account.email = Some(if email.is_empty() { "dev@orvit.local".to_string() } else { email.to_string() });
    account.signed_in_at = now();
    tracing::info!("signed in as {}", account.email.as_deref().unwrap_or_default());
    Ok(())
}

/// Activates a license key. Placeholder: accepts any key, and an empty one becomes a
/// development key.
pub fn activate(account: &mut Account, key: &str) -> Result<(), String> {
    if !account.signed_in() {
        return Err("먼저 로그인하세요.".into());
    }
    let key = normalize_key(key);
    let key = if key.is_empty() { "DEV0-0000-0000-0000".to_string() } else { key };
    account.license = Some(License { key, edition: "개발용 임시 라이선스".into(), activated_at: now() });
    tracing::info!("license activated");
    Ok(())
}

/// Upper-case, keep letters and digits, group by four: `abcd1234efgh` -> `ABCD-1234-EFGH`.
pub fn normalize_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    chars.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_normalized() {
        assert_eq!(normalize_key(" abcd-1234 efgh5678 "), "ABCD-1234-EFGH-5678");
        assert_eq!(normalize_key(""), "");
    }

    #[test]
    fn license_needs_sign_in_first() {
        let mut a = Account::default();
        assert!(activate(&mut a, "x").is_err());
        sign_in(&mut a, "", "").unwrap();
        activate(&mut a, "").unwrap();
        assert!(a.signed_in() && a.licensed());
        a.sign_out();
        assert!(!a.signed_in() && !a.licensed());
    }
}
