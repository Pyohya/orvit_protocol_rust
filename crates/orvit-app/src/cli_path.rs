//! 명령줄에서 `orvit`을 바로 쓰게 사용자 PATH(HKCU\Environment)에 실행 파일 폴더를 넣고 뺀다.
//! setx는 1024자에서 잘라 버리므로 레지스트리를 직접 고친다.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, serde::Serialize)]
pub struct PathStatus {
    /// orvit.exe가 있는 폴더
    pub dir: String,
    /// 사용자 PATH에 이 폴더가 있음
    pub installed: bool,
    /// PATH에서 먼저 잡히는 다른 orvit.exe
    pub shadowed_by: Option<String>,
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

fn same_dir(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches(['\\', '/']).to_ascii_lowercase().replace('/', "\\");
    norm(a) == norm(&b.to_string_lossy())
}

pub fn status() -> PathStatus {
    let dir = exe_dir().unwrap_or_default();
    let user = read_user_path().unwrap_or_default();
    let installed = user.split(';').any(|p| same_dir(&expand(p), &dir));
    // 지금 PATH(시스템 + 사용자)에서 먼저 나오는 orvit.exe가 이게 아니면 알려 준다
    let shadowed_by = std::env::var("PATH").ok().and_then(|p| {
        p.split(';').map(expand).find(|d| Path::new(d).join("orvit.exe").is_file()).filter(|d| !same_dir(d, &dir))
    });
    PathStatus { dir: dir.display().to_string(), installed, shadowed_by }
}

pub fn install() -> Result<PathStatus, String> {
    let dir = exe_dir().ok_or("실행 파일 위치를 알 수 없어요")?;
    // 못 읽은 걸 빈 PATH로 보고 쓰면 사용자의 PATH가 통째로 날아간다
    let user = read_user_path()?;
    if !user.split(';').any(|p| same_dir(&expand(p), &dir)) {
        let mut parts: Vec<&str> = user.split(';').filter(|p| !p.trim().is_empty()).collect();
        let d = dir.display().to_string();
        parts.push(&d);
        write_user_path(&parts.join(";"))?;
        tracing::info!("PATH에 추가했어요: {}", dir.display());
    }
    Ok(status())
}

pub fn uninstall() -> Result<PathStatus, String> {
    let dir = exe_dir().ok_or("실행 파일 위치를 알 수 없어요")?;
    let user = read_user_path()?;
    let kept: Vec<&str> = user.split(';').filter(|p| !p.trim().is_empty() && !same_dir(&expand(p), &dir)).collect();
    if kept.len() != user.split(';').filter(|p| !p.trim().is_empty()).count() {
        write_user_path(&kept.join(";"))?;
        tracing::info!("PATH에서 뺐어요: {}", dir.display());
    }
    Ok(status())
}

/// %USERPROFILE% 같은 변수 펼치기
fn expand(p: &str) -> String {
    let mut out = String::new();
    let mut rest = p;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) => {
                let name = &after[..j];
                out.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn read_user_path() -> Result<String, String> {
    use windows_sys::Win32::System::Registry::*;
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide("Environment");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return Err("사용자 환경 변수를 열지 못했어요".into());
        }
        let name = wide("Path");
        let mut ty: REG_VALUE_TYPE = 0;
        let mut size: u32 = 0;
        let r = RegQueryValueExW(key, name.as_ptr(), std::ptr::null(), &mut ty, std::ptr::null_mut(), &mut size);
        if r != 0 {
            RegCloseKey(key);
            // 값이 아직 없으면 빈 PATH
            return if r == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND {
                Ok(String::new())
            } else {
                Err("사용자 PATH를 읽지 못했어요".into())
            };
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        let r = RegQueryValueExW(key, name.as_ptr(), std::ptr::null(), &mut ty, buf.as_mut_ptr() as *mut u8, &mut size);
        RegCloseKey(key);
        if r != 0 {
            return Err("사용자 PATH를 읽지 못했어요".into());
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Ok(String::from_utf16_lossy(&buf[..len]))
    }
}

#[cfg(windows)]
fn write_user_path(value: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide("Environment");
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ | KEY_SET_VALUE, &mut key) != 0 {
            return Err("사용자 환경 변수를 열지 못했어요".into());
        }
        let name = wide("Path");
        let data = wide(value);
        // %USERPROFILE% 같은 항목이 살아 있게 REG_EXPAND_SZ로 쓴다
        let r = RegSetValueExW(key, name.as_ptr(), 0, REG_EXPAND_SZ, data.as_ptr() as *const u8, (data.len() * 2) as u32);
        RegCloseKey(key);
        if r != 0 {
            return Err("사용자 PATH를 쓰지 못했어요".into());
        }
        // 새로 여는 터미널이 바뀐 PATH를 받게 알린다
        let env = wide("Environment");
        let mut res: usize = 0;
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, env.as_ptr() as isize, SMTO_ABORTIFHUNG, 2000, &mut res);
        Ok(())
    }
}

#[cfg(not(windows))]
fn read_user_path() -> Result<String, String> {
    Err("Windows에서만 돼요".into())
}

#[cfg(not(windows))]
fn write_user_path(_: &str) -> Result<(), String> {
    Err("Windows에서만 돼요".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_dirs_loosely() {
        assert!(same_dir("C:\\Program Files\\Orvit\\", Path::new("c:\\program files\\orvit")));
        assert!(!same_dir("C:\\Program Files\\Orvit2", Path::new("C:\\Program Files\\Orvit")));
        // SAFETY: 이 테스트만 쓰는 변수
        unsafe { std::env::set_var("ORVIT_TEST_HOME", "C:\\Users\\a") };
        assert_eq!(expand("%ORVIT_TEST_HOME%\\bin"), "C:\\Users\\a\\bin");
        assert_eq!(expand("%NOPE_X%\\bin"), "%NOPE_X%\\bin");
    }
}
