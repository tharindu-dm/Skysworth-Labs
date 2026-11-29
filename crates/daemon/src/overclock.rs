//! Unprivileged GPU/CPU overclocking & telemetry reader, plus rootd forwarding.
use crate::root_client;
use std::ffi::{c_char, c_int, c_uint, c_ulonglong, c_void, CStr};
use std::fs;
use std::path::PathBuf;
use std::ptr;
use strikelabs_common::root::RootCommand;
use strikelabs_common::{CpuOverclock, GpuOverclock, GpuTuning, OverclockView};

pub struct OverclockReader {
    sys: PathBuf,
    proc: PathBuf,
    root: Option<PathBuf>,
}

impl OverclockReader {
    pub fn new(sys: PathBuf, proc: PathBuf, root: Option<PathBuf>) -> Self {
        Self { sys, proc, root }
    }

    pub fn read(&self) -> OverclockView {
        let root_err = match &self.root {
            Some(sock) => root_client::status(sock).err(),
            None => Some(root_client::NOT_INSTALLED.into()),
        };
        OverclockView { gpu: read_nvml_gpu(), cpu: self.read_cpu(), root: root_err }
    }

    pub fn apply_gpu(&self, tuning: GpuTuning) -> Result<OverclockView, String> {
        let sock = self.root.as_deref().ok_or(root_client::NOT_INSTALLED)?;
        root_client::send(sock, RootCommand::SetGpuOverclock(tuning))?;
        Ok(self.read())
    }

    pub fn reset_gpu(&self) -> Result<OverclockView, String> {
        let sock = self.root.as_deref().ok_or(root_client::NOT_INSTALLED)?;
        root_client::send(sock, RootCommand::ResetGpuOverclock)?;
        Ok(self.read())
    }

    fn read_cpu(&self) -> CpuOverclock {
        let model = fs::read_to_string(self.proc.join("cpuinfo"))
            .ok()
            .and_then(|t| parse_cpu_model(&t))
            .unwrap_or_else(|| "Processor".into());
        let rapl = self.sys.join("class/powercap/intel-rapl:0");
        let pl1_w = read_uw(&rapl.join("constraint_0_power_limit_uw"));
        let pl1_max_w = read_uw(&rapl.join("constraint_0_max_power_limit_uw"));
        let pl2_w = read_uw(&rapl.join("constraint_1_power_limit_uw"));
        CpuOverclock {
            model,
            pl1_w,
            pl1_max_w,
            pl2_w,
            supported: false,
            reason: "Multiplier, undervolt, and PL4/IccMax are locked on Intel 12th Gen H-series.".into(),
        }
    }
}

fn read_uw(path: &std::path::Path) -> Option<u32> {
    let uw: u64 = fs::read_to_string(path).ok()?.trim().parse().ok()?;
    Some((uw / 1_000_000) as u32)
}

pub fn parse_cpu_model(cpuinfo: &str) -> Option<String> {
    cpuinfo
        .lines()
        .find_map(|l| l.strip_prefix("model name"))
        .and_then(|rest| rest.split_once(':'))
        .map(|(_, v)| v.trim().to_string())
}

pub fn decode_throttle_reasons(mask: u64) -> Vec<String> {
    const FLAGS: &[(u64, &str)] = &[
        (0x0001, "GPU Idle"),
        (0x0002, "Applications Clocks"),
        (0x0004, "SW Power Cap"),
        (0x0008, "HW Slowdown"),
        (0x0010, "Sync Boost"),
        (0x0020, "SW Thermal Slowdown"),
        (0x0040, "HW Thermal Slowdown"),
        (0x0080, "HW Power Brake"),
        (0x0100, "Display Clock"),
    ];
    FLAGS.iter().filter(|(bit, _)| mask & bit != 0).map(|(_, name)| (*name).to_string()).collect()
}

type NvmlReturn = c_uint;
type NvmlDevice = *mut c_void;
const NVML_SUCCESS: NvmlReturn = 0;

struct NvmlRo {
    lib: *mut c_void,
}

impl NvmlRo {
    fn open() -> Option<Self> {
        let lib = unsafe { libc::dlopen(c"libnvidia-ml.so.1".as_ptr(), libc::RTLD_LAZY) };
        if lib.is_null() {
            return None;
        }
        let this = Self { lib };
        let init: unsafe extern "C" fn() -> NvmlReturn = this.sym(c"nvmlInit_v2")?;
        if unsafe { init() } != NVML_SUCCESS {
            return None;
        }
        Some(this)
    }

    fn sym<T>(&self, name: &CStr) -> Option<T> {
        let ptr = unsafe { libc::dlsym(self.lib, name.as_ptr()) };
        if ptr.is_null() {
            return None;
        }
        Some(unsafe { std::mem::transmute_copy(&ptr) })
    }
}

impl Drop for NvmlRo {
    fn drop(&mut self) {
        if let Some(shutdown) = self.sym::<unsafe extern "C" fn() -> NvmlReturn>(c"nvmlShutdown") {
            unsafe {
                shutdown();
            }
        }
        unsafe {
            libc::dlclose(self.lib);
        }
    }
}

fn read_nvml_gpu() -> Option<GpuOverclock> {
    let nvml = NvmlRo::open()?;
    let get_dev: unsafe extern "C" fn(c_uint, *mut NvmlDevice) -> NvmlReturn =
        nvml.sym(c"nvmlDeviceGetHandleByIndex_v2")?;
    let mut dev: NvmlDevice = ptr::null_mut();
    if unsafe { get_dev(0, &mut dev) } != NVML_SUCCESS {
        return None;
    }

    let mut name_buf = [0 as c_char; 96];
    let name = if let Some(f) =
        nvml.sym::<unsafe extern "C" fn(NvmlDevice, *mut c_char, c_uint) -> NvmlReturn>(c"nvmlDeviceGetName")
    {
        if unsafe { f(dev, name_buf.as_mut_ptr(), name_buf.len() as c_uint) } == NVML_SUCCESS {
            unsafe { CStr::from_ptr(name_buf.as_ptr()) }.to_string_lossy().into_owned()
        } else {
            "NVIDIA GPU".into()
        }
    } else {
        "NVIDIA GPU".into()
    };

    let clock = |kind: c_uint| -> Option<u32> {
        let f: unsafe extern "C" fn(NvmlDevice, c_uint, *mut c_uint) -> NvmlReturn =
            nvml.sym(c"nvmlDeviceGetClockInfo")?;
        let mut mhz = 0;
        (unsafe { f(dev, kind, &mut mhz) } == NVML_SUCCESS).then_some(mhz)
    };
    let max_clock = |kind: c_uint| -> Option<u32> {
        let f: unsafe extern "C" fn(NvmlDevice, c_uint, *mut c_uint) -> NvmlReturn =
            nvml.sym(c"nvmlDeviceGetMaxClockInfo")?;
        let mut mhz = 0;
        (unsafe { f(dev, kind, &mut mhz) } == NVML_SUCCESS).then_some(mhz)
    };
    let get_u32 = |sym: &CStr| -> Option<u32> {
        let f: unsafe extern "C" fn(NvmlDevice, *mut c_uint) -> NvmlReturn = nvml.sym(sym)?;
        let mut v = 0;
        (unsafe { f(dev, &mut v) } == NVML_SUCCESS).then_some(v)
    };
    let get_i32 = |sym: &CStr| -> Option<i32> {
        let f: unsafe extern "C" fn(NvmlDevice, *mut c_int) -> NvmlReturn = nvml.sym(sym)?;
        let mut v = 0;
        (unsafe { f(dev, &mut v) } == NVML_SUCCESS).then_some(v)
    };

    let (core_offset_min, core_offset_max) = nvml
        .sym::<unsafe extern "C" fn(NvmlDevice, *mut c_int, *mut c_int) -> NvmlReturn>(
            c"nvmlDeviceGetGpcClkMinMaxVfOffset",
        )
        .and_then(|f| {
            let (mut lo, mut hi) = (0, 0);
            (unsafe { f(dev, &mut lo, &mut hi) } == NVML_SUCCESS).then_some((Some(lo), Some(hi)))
        })
        .unwrap_or((None, None));

    let (power_min_w, power_max_w) = nvml
        .sym::<unsafe extern "C" fn(NvmlDevice, *mut c_uint, *mut c_uint) -> NvmlReturn>(
            c"nvmlDeviceGetPowerManagementLimitConstraints",
        )
        .and_then(|f| {
            let (mut lo, mut hi) = (0, 0);
            (unsafe { f(dev, &mut lo, &mut hi) } == NVML_SUCCESS)
                .then_some((Some(lo / 1000), Some(hi / 1000)))
        })
        .unwrap_or((None, None));

    let throttle_reasons = nvml
        .sym::<unsafe extern "C" fn(NvmlDevice, *mut c_ulonglong) -> NvmlReturn>(
            c"nvmlDeviceGetCurrentClocksThrottleReasons",
        )
        .and_then(|f| {
            let mut mask: c_ulonglong = 0;
            (unsafe { f(dev, &mut mask) } == NVML_SUCCESS).then(|| decode_throttle_reasons(mask))
        })
        .unwrap_or_default();

    Some(GpuOverclock {
        name,
        core_mhz: clock(0),
        core_max_mhz: max_clock(0),
        mem_mhz: clock(2),
        mem_max_mhz: max_clock(2),
        power_draw_w: get_u32(c"nvmlDeviceGetPowerUsage").map(|mw| mw as f32 / 1000.0),
        power_w: get_u32(c"nvmlDeviceGetPowerManagementLimit").map(|mw| mw / 1000),
        power_default_w: get_u32(c"nvmlDeviceGetPowerManagementDefaultLimit").map(|mw| mw / 1000),
        power_min_w,
        power_max_w,
        core_offset_mhz: get_i32(c"nvmlDeviceGetGpcClkVfOffset"),
        core_offset_min,
        core_offset_max,
        mem_offset_mhz: get_i32(c"nvmlDeviceGetMemClkVfOffset"),
        persistence: get_u32(c"nvmlDeviceGetPersistenceMode").map(|v| v != 0),
        pstate: get_u32(c"nvmlDeviceGetPerformanceState").map(|p| format!("P{p}")),
        pcie_gen: get_u32(c"nvmlDeviceGetCurrPcieLinkGeneration"),
        pcie_width: get_u32(c"nvmlDeviceGetCurrPcieLinkWidth"),
        throttle_reasons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cpu_model_from_cpuinfo() {
        let info = "processor\t: 0\nmodel name\t: 12th Gen Intel(R) Core(TM) i7-12650H\n";
        assert_eq!(parse_cpu_model(info).as_deref(), Some("12th Gen Intel(R) Core(TM) i7-12650H"));
    }

    #[test]
    fn decodes_throttle_bitmask() {
        assert_eq!(decode_throttle_reasons(0x0001 | 0x0004), vec!["GPU Idle", "SW Power Cap"]);
        assert!(decode_throttle_reasons(0).is_empty());
    }
}
