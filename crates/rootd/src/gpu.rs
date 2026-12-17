//! Root-level NVIDIA GPU tuning via dynamic loading of `libnvidia-ml.so.1`.
use skysworthlabs_common::GpuTuning;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::ptr;

const CORE_OFFSET_MIN: i32 = -250;
const CORE_OFFSET_MAX: i32 = 250;
const MEM_OFFSET_MIN: i32 = -500;
const MEM_OFFSET_MAX: i32 = 1000;
const MIN_POWER_W: u32 = 25;
const GPU_STATE_FILE: &str = "gpu.json";

type NvmlReturn = c_uint;
type NvmlDevice = *mut c_void;

const NVML_SUCCESS: NvmlReturn = 0;
const NVML_ERROR_NOT_SUPPORTED: NvmlReturn = 3;

struct Nvml {
    lib: *mut c_void,
}

impl Nvml {
    fn open() -> Result<Self, String> {
        let lib = unsafe { libc::dlopen(c"libnvidia-ml.so.1".as_ptr(), libc::RTLD_LAZY) };
        if lib.is_null() {
            return Err("libnvidia-ml.so.1 is not available".into());
        }
        let this = Self { lib };
        let init: unsafe extern "C" fn() -> NvmlReturn = this.sym(c"nvmlInit_v2")?;
        let rc = unsafe { init() };
        if rc != NVML_SUCCESS {
            return Err(this.error_str(rc));
        }
        Ok(this)
    }

    fn sym<T>(&self, name: &CStr) -> Result<T, String> {
        let ptr = unsafe { libc::dlsym(self.lib, name.as_ptr()) };
        if ptr.is_null() {
            return Err(format!("missing NVML symbol {}", name.to_string_lossy()));
        }
        Ok(unsafe { std::mem::transmute_copy(&ptr) })
    }

    fn error_str(&self, rc: NvmlReturn) -> String {
        if let Ok(err_fn) = self.sym::<unsafe extern "C" fn(NvmlReturn) -> *const c_char>(c"nvmlErrorString")
        {
            let ptr = unsafe { err_fn(rc) };
            if !ptr.is_null() {
                return unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
            }
        }
        format!("NVML error {rc}")
    }

    fn device0(&self) -> Result<NvmlDevice, String> {
        let get: unsafe extern "C" fn(c_uint, *mut NvmlDevice) -> NvmlReturn =
            self.sym(c"nvmlDeviceGetHandleByIndex_v2")?;
        let mut dev: NvmlDevice = ptr::null_mut();
        let rc = unsafe { get(0, &mut dev) };
        if rc != NVML_SUCCESS {
            return Err(self.error_str(rc));
        }
        Ok(dev)
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        if let Ok(shutdown) = self.sym::<unsafe extern "C" fn() -> NvmlReturn>(c"nvmlShutdown") {
            unsafe {
                shutdown();
            }
        }
        unsafe {
            libc::dlclose(self.lib);
        }
    }
}

/// Clamps GPU tuning parameters to safe hardware and conservative bounds.
pub fn clamp_tuning(
    tuning: &GpuTuning,
    nvml_core_bounds: Option<(i32, i32)>,
    power_bounds_w: Option<(u32, u32)>,
    max_clock_mhz: Option<u32>,
) -> GpuTuning {
    let (c_min, c_max) = nvml_core_bounds
        .map(|(lo, hi)| (lo.max(CORE_OFFSET_MIN), hi.min(CORE_OFFSET_MAX)))
        .unwrap_or((CORE_OFFSET_MIN, CORE_OFFSET_MAX));
    // Driver bounds wholly outside the safety cap leave nothing to choose from: no offset.
    let (c_min, c_max) = if c_min > c_max { (0, 0) } else { (c_min, c_max) };
    let (p_min, p_max) = power_bounds_w
        .map(|(lo, hi)| (lo.max(MIN_POWER_W), hi.max(MIN_POWER_W)))
        .unwrap_or((MIN_POWER_W, 350));
    let p_max = p_max.max(p_min);
    let clk_hi = max_clock_mhz.unwrap_or(2500).max(210);

    let (locked_core_min_mhz, locked_core_max_mhz) =
        match (tuning.locked_core_min_mhz, tuning.locked_core_max_mhz) {
            (Some(lo), Some(hi)) if lo > 0 && hi > 0 => {
                let lo = lo.clamp(210, clk_hi);
                let hi = hi.clamp(lo, clk_hi);
                (Some(lo), Some(hi))
            }
            _ => (None, None),
        };

    let (locked_mem_min_mhz, locked_mem_max_mhz) =
        match (tuning.locked_mem_min_mhz, tuning.locked_mem_max_mhz) {
            (Some(lo), Some(hi)) if lo > 0 && hi > 0 => {
                let lo = lo.clamp(200, 8000);
                let hi = hi.clamp(lo, 8000);
                (Some(lo), Some(hi))
            }
            _ => (None, None),
        };

    GpuTuning {
        core_offset_mhz: tuning.core_offset_mhz.clamp(c_min, c_max),
        mem_offset_mhz: tuning.mem_offset_mhz.clamp(MEM_OFFSET_MIN, MEM_OFFSET_MAX),
        power_w: tuning.power_w.clamp(p_min, p_max),
        locked_core_min_mhz,
        locked_core_max_mhz,
        locked_mem_min_mhz,
        locked_mem_max_mhz,
        persistence: tuning.persistence,
    }
}

pub fn apply_tracked(tuning: &GpuTuning, run: &std::path::Path) -> Result<(), String> {
    let marker = run.join(GPU_STATE_FILE);
    let part = marker.with_extension("part");
    let _ = std::fs::write(&part, b"{\"active\":true}\n").and_then(|()| std::fs::rename(&part, &marker));
    apply(tuning)
}

pub fn reset_if_applied(run: &std::path::Path) -> Result<(), String> {
    let marker = run.join(GPU_STATE_FILE);
    if !marker.exists() {
        return Ok(());
    }
    let res = reset();
    if res.is_ok() {
        let _ = std::fs::remove_file(&marker);
    }
    res
}

/// Validates that clock locks specify both positive bounds when enabled.
pub fn validate_tuning(tuning: &GpuTuning) -> Result<(), String> {
    match (tuning.locked_core_min_mhz, tuning.locked_core_max_mhz) {
        (None, None) => {}
        (Some(lo), Some(hi)) if lo > 0 && hi > 0 => {}
        _ => return Err("locked core clocks require both positive min and max MHz".into()),
    }
    match (tuning.locked_mem_min_mhz, tuning.locked_mem_max_mhz) {
        (None, None) => {}
        (Some(lo), Some(hi)) if lo > 0 && hi > 0 => {}
        _ => return Err("locked memory clocks require both positive min and max MHz".into()),
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum PowerLimitPlan {
    Skip,
    Apply(u32),
    Reject(String),
}

fn decide_power_limit(
    requested_w: u32,
    clamped_w: u32,
    bounds_w: Option<(u32, u32)>,
    default_w: Option<u32>,
    current_w: Option<u32>,
) -> PowerLimitPlan {
    if let Some((lo, hi)) = bounds_w {
        if lo >= hi {
            if requested_w == lo || default_w == Some(requested_w) || current_w == Some(requested_w) {
                return PowerLimitPlan::Skip;
            }
            return PowerLimitPlan::Reject(format!("power limit is locked at {lo} W on this GPU"));
        }
    }
    PowerLimitPlan::Apply(clamped_w)
}

pub fn apply(tuning: &GpuTuning) -> Result<(), String> {
    validate_tuning(tuning)?;
    let nvml = Nvml::open()?;
    let dev = nvml.device0()?;

    let core_bounds = read_core_offset_bounds(&nvml, dev);
    let power_bounds = read_power_bounds_w(&nvml, dev);
    let clamped = clamp_tuning(tuning, core_bounds, power_bounds, None);

    if let Ok(set_pm) =
        nvml.sym::<unsafe extern "C" fn(NvmlDevice, c_uint) -> NvmlReturn>(c"nvmlDeviceSetPersistenceMode")
    {
        let rc = unsafe { set_pm(dev, u32::from(clamped.persistence)) };
        if rc != NVML_SUCCESS && !(rc == NVML_ERROR_NOT_SUPPORTED && !clamped.persistence) {
            return Err(format!("persistence mode: {}", nvml.error_str(rc)));
        }
    }

    let default_w = read_default_power_w(&nvml, dev);
    let current_w = read_current_power_w(&nvml, dev);
    match decide_power_limit(tuning.power_w, clamped.power_w, power_bounds, default_w, current_w) {
        PowerLimitPlan::Skip => {}
        PowerLimitPlan::Reject(msg) => return Err(msg),
        PowerLimitPlan::Apply(target_w) => {
            let set_pl: unsafe extern "C" fn(NvmlDevice, c_uint) -> NvmlReturn =
                nvml.sym(c"nvmlDeviceSetPowerManagementLimit")?;
            let rc = unsafe { set_pl(dev, target_w * 1000) };
            if rc != NVML_SUCCESS {
                let matches_current = rc == NVML_ERROR_NOT_SUPPORTED
                    && (default_w == Some(target_w) || current_w == Some(target_w));
                if !matches_current {
                    return Err(format!("power limit: {}", nvml.error_str(rc)));
                }
            }
        }
    }

    match nvml.sym::<unsafe extern "C" fn(NvmlDevice, c_int) -> NvmlReturn>(c"nvmlDeviceSetGpcClkVfOffset") {
        Ok(set_gpc) => {
            let rc = unsafe { set_gpc(dev, clamped.core_offset_mhz) };
            if rc != NVML_SUCCESS && !(rc == NVML_ERROR_NOT_SUPPORTED && clamped.core_offset_mhz == 0) {
                return Err(format!("core offset: {}", nvml.error_str(rc)));
            }
        }
        Err(_) if clamped.core_offset_mhz == 0 => {}
        Err(e) => return Err(e),
    }

    match nvml.sym::<unsafe extern "C" fn(NvmlDevice, c_int) -> NvmlReturn>(c"nvmlDeviceSetMemClkVfOffset") {
        Ok(set_mem) => {
            let rc = unsafe { set_mem(dev, clamped.mem_offset_mhz) };
            if rc != NVML_SUCCESS && !(rc == NVML_ERROR_NOT_SUPPORTED && clamped.mem_offset_mhz == 0) {
                return Err(format!("memory offset: {}", nvml.error_str(rc)));
            }
        }
        Err(_) if clamped.mem_offset_mhz == 0 => {}
        Err(e) => return Err(e),
    }

    match (clamped.locked_core_min_mhz, clamped.locked_core_max_mhz) {
        (Some(lo), Some(hi)) => {
            let lock: unsafe extern "C" fn(NvmlDevice, c_uint, c_uint) -> NvmlReturn =
                nvml.sym(c"nvmlDeviceSetGpuLockedClocks")?;
            let rc = unsafe { lock(dev, lo, hi) };
            if rc != NVML_SUCCESS {
                return Err(format!("locked core clocks: {}", nvml.error_str(rc)));
            }
        }
        _ => {
            let reset_clk: unsafe extern "C" fn(NvmlDevice) -> NvmlReturn =
                nvml.sym(c"nvmlDeviceResetGpuLockedClocks")?;
            let _ = unsafe { reset_clk(dev) };
        }
    }

    match (clamped.locked_mem_min_mhz, clamped.locked_mem_max_mhz) {
        (Some(lo), Some(hi)) => {
            let lock: unsafe extern "C" fn(NvmlDevice, c_uint, c_uint) -> NvmlReturn =
                nvml.sym(c"nvmlDeviceSetMemoryLockedClocks")?;
            let rc = unsafe { lock(dev, lo, hi) };
            if rc != NVML_SUCCESS {
                return Err(format!("locked memory clocks: {}", nvml.error_str(rc)));
            }
        }
        _ => {
            let reset_clk: unsafe extern "C" fn(NvmlDevice) -> NvmlReturn =
                nvml.sym(c"nvmlDeviceResetMemoryLockedClocks")?;
            let _ = unsafe { reset_clk(dev) };
        }
    }

    Ok(())
}

pub fn reset() -> Result<(), String> {
    let nvml = Nvml::open()?;
    let dev = nvml.device0()?;

    if let Ok(reset_gpc) =
        nvml.sym::<unsafe extern "C" fn(NvmlDevice) -> NvmlReturn>(c"nvmlDeviceResetGpuLockedClocks")
    {
        let _ = unsafe { reset_gpc(dev) };
    }
    if let Ok(reset_mem) =
        nvml.sym::<unsafe extern "C" fn(NvmlDevice) -> NvmlReturn>(c"nvmlDeviceResetMemoryLockedClocks")
    {
        let _ = unsafe { reset_mem(dev) };
    }
    if let Ok(set_gpc) =
        nvml.sym::<unsafe extern "C" fn(NvmlDevice, c_int) -> NvmlReturn>(c"nvmlDeviceSetGpcClkVfOffset")
    {
        let _ = unsafe { set_gpc(dev, 0) };
    }
    if let Ok(set_mem) =
        nvml.sym::<unsafe extern "C" fn(NvmlDevice, c_int) -> NvmlReturn>(c"nvmlDeviceSetMemClkVfOffset")
    {
        let _ = unsafe { set_mem(dev, 0) };
    }
    if let (Ok(get_def), Ok(set_pl)) = (
        nvml.sym::<unsafe extern "C" fn(NvmlDevice, *mut c_uint) -> NvmlReturn>(
            c"nvmlDeviceGetPowerManagementDefaultLimit",
        ),
        nvml.sym::<unsafe extern "C" fn(NvmlDevice, c_uint) -> NvmlReturn>(
            c"nvmlDeviceSetPowerManagementLimit",
        ),
    ) {
        let mut def_mw: c_uint = 0;
        if unsafe { get_def(dev, &mut def_mw) } == NVML_SUCCESS && def_mw > 0 {
            let _ = unsafe { set_pl(dev, def_mw) };
        }
    }
    if let Ok(set_pm) =
        nvml.sym::<unsafe extern "C" fn(NvmlDevice, c_uint) -> NvmlReturn>(c"nvmlDeviceSetPersistenceMode")
    {
        let _ = unsafe { set_pm(dev, 0) };
    }
    Ok(())
}

fn read_core_offset_bounds(nvml: &Nvml, dev: NvmlDevice) -> Option<(i32, i32)> {
    let f: unsafe extern "C" fn(NvmlDevice, *mut c_int, *mut c_int) -> NvmlReturn =
        nvml.sym(c"nvmlDeviceGetGpcClkMinMaxVfOffset").ok()?;
    let (mut lo, mut hi) = (0, 0);
    if unsafe { f(dev, &mut lo, &mut hi) } == NVML_SUCCESS {
        Some((lo, hi))
    } else {
        None
    }
}

fn read_power_bounds_w(nvml: &Nvml, dev: NvmlDevice) -> Option<(u32, u32)> {
    let f: unsafe extern "C" fn(NvmlDevice, *mut c_uint, *mut c_uint) -> NvmlReturn =
        nvml.sym(c"nvmlDeviceGetPowerManagementLimitConstraints").ok()?;
    let (mut lo, mut hi) = (0, 0);
    if unsafe { f(dev, &mut lo, &mut hi) } == NVML_SUCCESS {
        Some((lo / 1000, hi / 1000))
    } else {
        None
    }
}

fn read_default_power_w(nvml: &Nvml, dev: NvmlDevice) -> Option<u32> {
    let f: unsafe extern "C" fn(NvmlDevice, *mut c_uint) -> NvmlReturn =
        nvml.sym(c"nvmlDeviceGetPowerManagementDefaultLimit").ok()?;
    let mut mw: c_uint = 0;
    if unsafe { f(dev, &mut mw) } == NVML_SUCCESS && mw > 0 {
        Some(mw / 1000)
    } else {
        None
    }
}

fn read_current_power_w(nvml: &Nvml, dev: NvmlDevice) -> Option<u32> {
    let f: unsafe extern "C" fn(NvmlDevice, *mut c_uint) -> NvmlReturn =
        nvml.sym(c"nvmlDeviceGetPowerManagementLimit").ok()?;
    let mut mw: c_uint = 0;
    if unsafe { f(dev, &mut mw) } == NVML_SUCCESS && mw > 0 {
        Some(mw / 1000)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_offsets_power_and_locked_clocks() {
        let raw = GpuTuning {
            core_offset_mhz: 900,
            mem_offset_mhz: -900,
            power_w: 200,
            locked_core_min_mhz: Some(100),
            locked_core_max_mhz: Some(5000),
            locked_mem_min_mhz: Some(0),
            locked_mem_max_mhz: Some(0),
            persistence: true,
        };
        let clamped = clamp_tuning(&raw, Some((-1000, 200)), Some((1, 75)), Some(2100));
        assert_eq!(clamped.core_offset_mhz, 200);
        assert_eq!(clamped.mem_offset_mhz, -500);
        assert_eq!(clamped.power_w, 75);
        assert_eq!(clamped.locked_core_min_mhz, Some(210));
        assert_eq!(clamped.locked_core_max_mhz, Some(2100));
        assert_eq!(clamped.locked_mem_min_mhz, None);
        assert_eq!(clamped.locked_mem_max_mhz, None);
        assert!(clamped.persistence);
    }

    #[test]
    fn validates_partial_or_zero_clock_locks() {
        let base = GpuTuning {
            core_offset_mhz: 0,
            mem_offset_mhz: 0,
            power_w: 45,
            locked_core_min_mhz: None,
            locked_core_max_mhz: None,
            locked_mem_min_mhz: None,
            locked_mem_max_mhz: None,
            persistence: false,
        };
        assert!(validate_tuning(&base).is_ok());
        assert!(validate_tuning(&GpuTuning { locked_mem_min_mhz: Some(405), ..base.clone() }).is_err());
        assert!(validate_tuning(&GpuTuning { locked_mem_max_mhz: Some(5000), ..base.clone() }).is_err());
        assert!(validate_tuning(&GpuTuning {
            locked_mem_min_mhz: Some(0),
            locked_mem_max_mhz: Some(5000),
            ..base.clone()
        })
        .is_err());
        assert!(validate_tuning(&GpuTuning { locked_core_min_mhz: Some(210), ..base.clone() }).is_err());
        assert!(validate_tuning(&GpuTuning {
            locked_core_min_mhz: Some(210),
            locked_core_max_mhz: Some(1800),
            ..base
        })
        .is_ok());
    }

    #[test]
    fn power_limit_plan_handles_locked_and_unknown_bounds() {
        assert_eq!(decide_power_limit(45, 45, Some((45, 45)), Some(45), Some(45)), PowerLimitPlan::Skip);
        assert!(matches!(
            decide_power_limit(35, 45, Some((45, 45)), Some(45), Some(45)),
            PowerLimitPlan::Reject(_)
        ));
        assert_eq!(decide_power_limit(35, 35, Some((25, 75)), Some(60), Some(60)), PowerLimitPlan::Apply(35));
        assert_eq!(decide_power_limit(50, 50, None, None, None), PowerLimitPlan::Apply(50));
    }

    #[test]
    fn odd_driver_bounds_never_panic() {
        let raw = GpuTuning {
            core_offset_mhz: 0,
            mem_offset_mhz: 0,
            power_w: 100,
            locked_core_min_mhz: Some(300),
            locked_core_max_mhz: Some(400),
            locked_mem_min_mhz: None,
            locked_mem_max_mhz: None,
            persistence: false,
        };
        // Offset range outside the safety cap, inverted power range, clock ceiling under the floor.
        let clamped = clamp_tuning(&raw, Some((300, 400)), Some((300, 100)), Some(100));
        assert!((CORE_OFFSET_MIN..=CORE_OFFSET_MAX).contains(&clamped.core_offset_mhz));
        assert!(clamped.power_w >= MIN_POWER_W);
        assert_eq!(
            clamped.locked_core_min_mhz.zip(clamped.locked_core_max_mhz).map(|(lo, hi)| lo <= hi),
            Some(true)
        );
    }
}
