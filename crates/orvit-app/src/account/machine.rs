//! 라이선스 서버에 보내는 PC id. Windows MachineGuid를 sha256해서 보내고, 원래 값은 밖으로 나가지 않는다.
//! MachineGuid는 Windows를 새로 설치하면 바뀐다. 그때는 새 PC로 보고, 예전 등록은 설정에서 해제하면 된다.

use std::path::Path;

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    /// sha256 hex 64자
    pub id: String,
    /// 계정과 라이선스 화면에 보일 이름 (컴퓨터 이름)
    pub name: String,
}

impl Machine {
    pub fn detect(data: &Path) -> Self {
        let seed = machine_guid().unwrap_or_else(|| fallback_seed(data));
        let name =
            std::env::var("COMPUTERNAME").ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| "이 PC".into());
        Self { id: hash(&seed), name }
    }
}

fn hash(seed: &str) -> String {
    let digest = Sha256::digest(format!("orvit-machine:{}", seed.trim().to_ascii_lowercase()));
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// MachineGuid를 못 읽는 PC(권한, 비 Windows)는 데이터 폴더에 무작위 값을 만들어 둔다
fn fallback_seed(data: &Path) -> String {
    let file = data.join("machine-id");
    if let Ok(s) = std::fs::read_to_string(&file)
        && s.trim().len() >= 16
    {
        return s.trim().to_string();
    }
    let mut bytes = [0u8; 16];
    let _ = getrandom::fill(&mut bytes);
    let s: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let _ = std::fs::write(&file, &s);
    s
}

#[cfg(windows)]
fn machine_guid() -> Option<String> {
    use windows_sys::Win32::System::Registry::*;
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let sub = wide("SOFTWARE\\Microsoft\\Cryptography");
    let name = wide("MachineGuid");
    let mut buf = [0u16; 64];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // 32비트로 돌아도 64비트 레지스트리를 본다
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            sub.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if r != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let guid = String::from_utf16_lossy(&buf[..len]);
    (guid.len() >= 16).then_some(guid)
}

#[cfg(not(windows))]
fn machine_guid() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_is_a_stable_hash() {
        let a = hash("6F9619FF-8B86-D011-B42D-00C04FC964FF");
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(a, hash(" 6f9619ff-8b86-d011-b42d-00c04fc964ff "));
        assert_ne!(a, hash("6F9619FF-8B86-D011-B42D-00C04FC964FE"));
    }

    #[test]
    fn this_pc_has_an_id() {
        let dir = std::env::temp_dir().join(format!("orvit-machine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = Machine::detect(&dir);
        assert_eq!(m.id.len(), 64);
        assert_eq!(m, Machine::detect(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }
}
