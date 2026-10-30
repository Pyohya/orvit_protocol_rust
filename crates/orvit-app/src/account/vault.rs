//! 로그인 세션을 Windows 자격 증명 관리자에 둔다 (제어판 > 자격 증명 관리자 > Windows 자격 증명,
//! "Orvit Protocol/..." 항목). 파일에는 남기지 않는다.

pub trait Vault: Send + Sync {
    fn get(&self) -> Option<String>;
    fn set(&self, secret: &str) -> Result<(), String>;
    fn clear(&self);
}

pub struct CredentialStore {
    target: String,
}

impl CredentialStore {
    pub fn new(target: impl Into<String>) -> Self {
        Self { target: target.into() }
    }
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
impl Vault for CredentialStore {
    fn get(&self) -> Option<String> {
        use windows_sys::Win32::Security::Credentials::*;
        let target = wide(&self.target);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        unsafe {
            if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 {
                return None;
            }
            let c = &*cred;
            let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            let out = String::from_utf8(blob.to_vec()).ok();
            CredFree(cred.cast());
            out.filter(|s| !s.is_empty())
        }
    }

    fn set(&self, secret: &str) -> Result<(), String> {
        use windows_sys::Win32::Security::Credentials::*;
        let mut target = wide(&self.target);
        let mut user = wide("Orvit Protocol");
        let mut blob = secret.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: std::ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            // 이 PC의 이 Windows 사용자에게만. 로밍 프로필로 다른 PC에 퍼지지 않는다
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: user.as_mut_ptr(),
        };
        if unsafe { CredWriteW(&cred, 0) } == 0 {
            return Err(format!(
                "로그인 정보를 Windows 자격 증명 관리자에 저장하지 못했어요 ({})",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    fn clear(&self) {
        use windows_sys::Win32::Security::Credentials::*;
        let target = wide(&self.target);
        unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
    }
}

#[cfg(not(windows))]
impl Vault for CredentialStore {
    fn get(&self) -> Option<String> {
        None
    }

    fn set(&self, _secret: &str) -> Result<(), String> {
        Err("로그인 정보 저장은 Windows에서만 돼요".into())
    }

    fn clear(&self) {}
}

/// 테스트용
#[cfg(test)]
#[derive(Default)]
pub struct Memory(parking_lot::Mutex<Option<String>>);

#[cfg(test)]
impl Vault for Memory {
    fn get(&self) -> Option<String> {
        self.0.lock().clone()
    }

    fn set(&self, secret: &str) -> Result<(), String> {
        *self.0.lock() = Some(secret.to_string());
        Ok(())
    }

    fn clear(&self) {
        *self.0.lock() = None;
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_credential_manager() {
        let v = CredentialStore::new(format!("Orvit Protocol/test-{}", std::process::id()));
        v.clear();
        assert_eq!(v.get(), None);
        v.set("abc.def%3D").unwrap();
        assert_eq!(v.get().as_deref(), Some("abc.def%3D"));
        v.set("second").unwrap();
        assert_eq!(v.get().as_deref(), Some("second"));
        v.clear();
        assert_eq!(v.get(), None);
    }
}
