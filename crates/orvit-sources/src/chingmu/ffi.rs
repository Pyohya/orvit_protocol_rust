//! Bindings to ChingMu's `CMVrpn.dll`.
//!
//! The DLL runs its own VRPN thread and calls the hierarchy callbacks from it. The
//! callbacks are plain `extern "C"` functions that only take a short global lock and never
//! call back into the DLL. The library is loaded once and never unloaded.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use parking_lot::Mutex;

pub const MAX_BONES: usize = 150;
/// Hierarchy sensor ids: human `h` owns `[BASE + h*150, BASE + (h+1)*150)`.
pub const SENSOR_BASE: i32 = 300;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VrpnTimeval {
    pub tv_sec: i32,
    pub tv_usec: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct VrpnHierarchy {
    pub msg_time: VrpnTimeval,
    pub sensor: i32,
    pub parent: i32,
    pub name: [c_char; 127],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VrpnEndHierarchyMsg {
    pub msg_time: VrpnTimeval,
    pub retarget_flag: i32,
}

const _: () = assert!(std::mem::size_of::<VrpnHierarchy>() == 144);
const _: () = assert!(std::mem::size_of::<VrpnEndHierarchyMsg>() == 12);

type UpdateCb = unsafe extern "C" fn(*mut c_void, VrpnHierarchy);
type ResetCb = unsafe extern "C" fn(*mut c_void, VrpnTimeval);
type EndCb = unsafe extern "C" fn(*mut c_void, VrpnEndHierarchyMsg);

type FnVoid = unsafe extern "C" fn();
type FnEnableLog = unsafe extern "C" fn(bool);
type FnConnect = unsafe extern "C" fn(*const c_char) -> bool;
type FnRetarget = unsafe extern "C" fn(*const c_char, c_int, c_int, *mut c_int, *mut f64, *mut f64, *mut c_int) -> bool;
type FnSkeleton = unsafe extern "C" fn(*const c_char, c_int, *mut c_int, *mut f64, *mut f64, *mut c_int) -> bool;
type FnTracker = unsafe extern "C" fn(*const c_char, c_int, c_int, c_int, bool) -> f64;
type FnTrackerDetected = unsafe extern "C" fn(*const c_char, c_int, c_int) -> bool;
type FnRegUpdate = unsafe extern "C" fn(*const c_char, *mut c_void, UpdateCb) -> bool;
type FnRegReset = unsafe extern "C" fn(*const c_char, *mut c_void, ResetCb) -> bool;
type FnRegEnd = unsafe extern "C" fn(*const c_char, *mut c_void, EndCb) -> bool;

pub struct Api {
    _lib: libloading::Library,
    pub path: PathBuf,
    start: FnVoid,
    quit: FnVoid,
    enable_log: Option<FnEnableLog>,
    connect: Option<FnConnect>,
    retarget: FnRetarget,
    skeleton: Option<FnSkeleton>,
    tracker: Option<FnTracker>,
    tracker_detected: Option<FnTrackerDetected>,
    reg_update: FnRegUpdate,
    reg_reset: FnRegReset,
    reg_end: FnRegEnd,
    unreg_update: Option<FnRegUpdate>,
    unreg_reset: Option<FnRegReset>,
    unreg_end: Option<FnRegEnd>,
}

// The function pointers are plain C entry points; calls are serialized by the source thread.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

static API: OnceLock<Result<Api, String>> = OnceLock::new();
static STARTED: Mutex<bool> = Mutex::new(false);

/// Candidate locations for `CMVrpn.dll`, most specific first.
pub fn candidates(configured: &str, data_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if !configured.trim().is_empty() {
        let p = PathBuf::from(configured.trim());
        out.push(if p.is_dir() { p.join("CMVrpn.dll") } else { p });
    }
    let mut roots = vec![data_dir.to_path_buf()];
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        roots.push(dir.to_path_buf());
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    for r in roots {
        for rel in [
            "CMVrpn.dll",
            "sdk/chingmu/CMVrpn.dll",
            "VRPN_VMC_Standalone (2)/dll/CMVrpn.dll",
            "ChingMuPythonSDKs-main/CMVrpn.dll",
        ] {
            out.push(r.join(rel));
        }
    }
    out
}

impl Api {
    /// Loads the DLL once per process. Later calls return the same instance even if a
    /// different path is requested, because a VRPN DLL cannot be safely unloaded.
    pub fn get(paths: &[PathBuf]) -> Result<&'static Api, String> {
        if let Some(api) = Self::loaded() {
            return Ok(api);
        }
        // A missing file is not cached, so fixing the path in settings works without a
        // restart; a file that fails to load is (it would fail the same way again).
        let path = paths
            .iter()
            .find(|p| p.is_file())
            .ok_or_else(|| "CMVrpn.dll not found (set its path in ChingMu settings)".to_string())?;
        API.get_or_init(|| unsafe { Api::load(path) }).as_ref().map_err(|e| e.clone())
    }

    /// The library if a previous [`Api::get`] loaded it.
    pub fn loaded() -> Option<&'static Api> {
        API.get().and_then(|r| r.as_ref().ok())
    }

    unsafe fn load(path: &Path) -> Result<Api, String> {
        // Resolve the DLL's own dependencies from its folder.
        #[cfg(windows)]
        let lib = unsafe {
            libloading::os::windows::Library::load_with_flags(
                path,
                libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH,
            )
            .map(libloading::Library::from)
        };
        #[cfg(not(windows))]
        let lib = unsafe { libloading::Library::new(path) };
        let lib = lib.map_err(|e| format!("{}: {e}", path.display()))?;

        unsafe fn req<T: Copy>(lib: &libloading::Library, name: &str) -> Result<T, String> {
            unsafe { lib.get::<T>(name.as_bytes()).map(|s| *s).map_err(|e| format!("{name}: {e}")) }
        }
        unsafe fn opt<T: Copy>(lib: &libloading::Library, names: &[&str]) -> Option<T> {
            names.iter().find_map(|n| unsafe { lib.get::<T>(n.as_bytes()).ok().map(|s| *s) })
        }
        unsafe {
            Ok(Api {
                start: req(&lib, "CMVrpnStartExtern")?,
                quit: req(&lib, "CMVrpnQuitExtern")?,
                enable_log: opt(&lib, &["CMVrpnEnableLog"]),
                connect: opt(&lib, &["CMPluginConnectServer"]),
                retarget: req(&lib, "CMRetargetHumanExternTC")?,
                skeleton: opt(&lib, &["CMHumanGlobalTLocalRTC"]),
                tracker: opt(&lib, &["CMTrackerExtern"]),
                tracker_detected: opt(&lib, &["CMTrackerExternIsDetected"]),
                reg_update: req(&lib, "CMPluginRegisterUpdateHierarchy")?,
                reg_reset: req(&lib, "CMPluginRegisterResetHierarchy")?,
                reg_end: req(&lib, "CMPluginRegisterEndHierarchy")?,
                unreg_update: opt(&lib, &["CMPluginUnRegisterUpdateHierarchy", "CMPLuginUnRegisterUpdateHierarchy"]),
                unreg_reset: opt(&lib, &["CMPluginUnRegisterResetHierarchy", "CMPLuginUnRegisterResetHierarchy"]),
                unreg_end: opt(&lib, &["CMPluginUnRegisterEndHierarchy", "CMPLuginUnRegisterEndHierarchy"]),
                path: path.to_path_buf(),
                _lib: lib,
            })
        }
    }

    /// Starts the DLL's VRPN thread once per process.
    pub fn ensure_started(&self, log: bool) {
        let mut started = STARTED.lock();
        if !*started {
            unsafe { (self.start)() };
            *started = true;
        }
        if let Some(f) = self.enable_log {
            unsafe { f(log) };
        }
    }

    /// Stops the VRPN thread. Only called at process exit.
    pub fn shutdown(&self) {
        let mut started = STARTED.lock();
        if *started {
            unsafe { (self.quit)() };
            *started = false;
        }
    }

    pub fn has_skeleton(&self) -> bool {
        self.skeleton.is_some()
    }

    pub fn has_trackers(&self) -> bool {
        self.tracker.is_some() && self.tracker_detected.is_some()
    }

    /// `true` when connected; DLLs without `CMPluginConnectServer` connect implicitly.
    pub fn connect(&self, addr: &CString) -> bool {
        match self.connect {
            Some(f) => unsafe { f(addr.as_ptr()) },
            None => true,
        }
    }

    pub fn register_hierarchy(&self, addr: &CString) -> bool {
        unsafe {
            let u = (self.reg_update)(addr.as_ptr(), std::ptr::null_mut(), on_update);
            let r = (self.reg_reset)(addr.as_ptr(), std::ptr::null_mut(), on_reset);
            let e = (self.reg_end)(addr.as_ptr(), std::ptr::null_mut(), on_end);
            if !(u && r && e) {
                self.unregister_hierarchy(addr);
                return false;
            }
            true
        }
    }

    pub fn unregister_hierarchy(&self, addr: &CString) {
        unsafe {
            if let Some(f) = self.unreg_update {
                f(addr.as_ptr(), std::ptr::null_mut(), on_update);
            }
            if let Some(f) = self.unreg_reset {
                f(addr.as_ptr(), std::ptr::null_mut(), on_reset);
            }
            if let Some(f) = self.unreg_end {
                f(addr.as_ptr(), std::ptr::null_mut(), on_end);
            }
        }
    }

    /// Retargeted humanoid for one human. Buffers must hold `MAX_BONES` entries.
    pub fn retarget(&self, addr: &CString, human: i32, frame: i32, out: &mut PoseBuffers) -> bool {
        unsafe {
            (self.retarget)(
                addr.as_ptr(),
                human,
                frame,
                &mut out.timecode,
                out.pos.as_mut_ptr(),
                out.quat.as_mut_ptr(),
                out.detected.as_mut_ptr(),
            )
        }
    }

    /// Raw solver skeleton: 23 bones, global translation (mm) and local rotation.
    pub fn skeleton(&self, addr: &CString, human: i32, out: &mut PoseBuffers) -> bool {
        let Some(f) = self.skeleton else { return false };
        unsafe {
            f(
                addr.as_ptr(),
                human,
                &mut out.timecode,
                out.pos.as_mut_ptr(),
                out.quat.as_mut_ptr(),
                out.detected.as_mut_ptr(),
            )
        }
    }

    /// Tracker pose: position mm `[x,y,z]` and quaternion `[x,y,z,w]`, or `None` when not
    /// detected. `IsDetected` must come after the component reads (SDK quirk).
    pub fn tracker(&self, addr: &CString, id: i32, frame: i32) -> Option<([f64; 3], [f64; 4])> {
        let (Some(get), Some(det)) = (self.tracker, self.tracker_detected) else { return None };
        unsafe {
            let mut c = [0.0f64; 7];
            for (i, v) in c.iter_mut().enumerate() {
                *v = get(addr.as_ptr(), id, i as c_int, frame, false);
            }
            if !det(addr.as_ptr(), id, frame) {
                return None;
            }
            Some(([c[0], c[1], c[2]], [c[3], c[4], c[5], c[6]]))
        }
    }
}

pub struct PoseBuffers {
    pub timecode: c_int,
    pub pos: [f64; MAX_BONES * 3],
    pub quat: [f64; MAX_BONES * 4],
    pub detected: [c_int; MAX_BONES],
}

impl Default for PoseBuffers {
    fn default() -> Self {
        Self { timecode: 0, pos: [0.0; MAX_BONES * 3], quat: [0.0; MAX_BONES * 4], detected: [0; MAX_BONES] }
    }
}

// Hierarchy store, filled by DLL callbacks

#[derive(Debug, Clone, Default)]
pub struct Hierarchy {
    /// sensor -> (parent sensor, name)
    pub bones: std::collections::BTreeMap<i32, (i32, String)>,
    /// Bumped on every reset/end so consumers rebuild their maps.
    pub generation: u64,
    pub ended: Option<i32>,
}

static HIERARCHY: Mutex<Hierarchy> =
    Mutex::new(Hierarchy { bones: std::collections::BTreeMap::new(), generation: 0, ended: None });

pub fn hierarchy() -> Hierarchy {
    HIERARCHY.lock().clone()
}

pub fn hierarchy_generation() -> u64 {
    HIERARCHY.lock().generation
}

fn decode_name(raw: &[c_char]) -> String {
    let bytes: Vec<u8> = raw.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    match std::str::from_utf8(&bytes) {
        Ok(s) => s.to_string(),
        // ChingMu tools on Chinese Windows send GBK.
        Err(_) => encoding_rs::GBK.decode(&bytes).0.into_owned(),
    }
}

unsafe extern "C" fn on_update(_user: *mut c_void, h: VrpnHierarchy) {
    let name = decode_name(&h.name);
    let mut st = HIERARCHY.lock();
    st.bones.insert(h.sensor, (h.parent, name));
}

unsafe extern "C" fn on_reset(_user: *mut c_void, _t: VrpnTimeval) {
    let mut st = HIERARCHY.lock();
    st.bones.clear();
    st.ended = None;
    st.generation += 1;
}

unsafe extern "C" fn on_end(_user: *mut c_void, m: VrpnEndHierarchyMsg) {
    let mut st = HIERARCHY.lock();
    st.ended = Some(m.retarget_flag);
    st.generation += 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gbk_names_decode() {
        // "左手" in GBK.
        let raw: Vec<c_char> = [0xD7u8, 0xF3, 0xCA, 0xD6, 0].iter().map(|&b| b as c_char).collect();
        assert_eq!(decode_name(&raw), "左手");
        let raw: Vec<c_char> = b"Hips\0junk".iter().map(|&b| b as c_char).collect();
        assert_eq!(decode_name(&raw), "Hips");
    }
}
