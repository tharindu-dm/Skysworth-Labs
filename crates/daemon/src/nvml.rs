//! Persistent NVML loader (`libnvidia-ml.so.1`) shared by vitals and overclocking.
//! Opened once per process so telemetry never spawns `nvidia-smi` or repeats `dlopen`.
use skysworthlabs_common::{GpuOverclock, GpuVitals};
use std::ffi::{c_char, c_int, c_uint, c_ulonglong, c_void, CStr};
use std::ptr;
use std::sync::{Mutex, OnceLock};

type NvmlReturn = c_uint;
type NvmlDevice = *mut c_void;

const NVML_SUCCESS: NvmlReturn = 0;

#[repr(C)]
struct NvmlUtilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
struct NvmlMemory {
    total: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

struct NvmlLib {
    lib: *mut c_void,
}

// SAFETY: Access is serialized behind `NVML_SESSION` Mutex; `lib` is an opened
// shared-library handle kept alive for the lifetime of the process.
unsafe impl Send for NvmlLib {}

impl NvmlLib {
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

    fn device0(&self) -> Option<NvmlDevice> {
        let get_dev: unsafe extern "C" fn(c_uint, *mut NvmlDevice) -> NvmlReturn =
            self.sym(c"nvmlDeviceGetHandleByIndex_v2")?;
        let mut dev: NvmlDevice = ptr::null_mut();
        (unsafe { get_dev(0, &mut dev) } == NVML_SUCCESS).then_some(dev)
    }

    fn device_name(&self, dev: NvmlDevice) -> String {
        let mut name_buf = [0 as c_char; 96];
        if let Some(f) = self
            .sym::<unsafe extern "C" fn(NvmlDevice, *mut c_char, c_uint) -> NvmlReturn>(c"nvmlDeviceGetName")
        {
            if unsafe { f(dev, name_buf.as_mut_ptr(), name_buf.len() as c_uint) } == NVML_SUCCESS {
                return unsafe { CStr::from_ptr(name_buf.as_ptr()) }.to_string_lossy().into_owned();
            }
        }
        "NVIDIA GPU".into()
    }

    fn get_u32(&self, dev: NvmlDevice, sym: &CStr) -> Option<u32> {
        let f: unsafe extern "C" fn(NvmlDevice, *mut c_uint) -> NvmlReturn = self.sym(sym)?;
        let mut v = 0;
        (unsafe { f(dev, &mut v) } == NVML_SUCCESS).then_some(v)
    }

    fn get_i32(&self, dev: NvmlDevice, sym: &CStr) -> Option<i32> {
        let f: unsafe extern "C" fn(NvmlDevice, *mut c_int) -> NvmlReturn = self.sym(sym)?;
        let mut v = 0;
        (unsafe { f(dev, &mut v) } == NVML_SUCCESS).then_some(v)
    }
}

impl Drop for NvmlLib {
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

fn with_nvml<R>(f: impl FnOnce(&NvmlLib, NvmlDevice) -> Option<R>) -> Option<R> {
    static SESSION: OnceLock<Mutex<Option<NvmlLib>>> = OnceLock::new();
    let mutex = SESSION.get_or_init(|| Mutex::new(NvmlLib::open()));
    let guard = mutex.lock().ok()?;
    let nvml = guard.as_ref()?;
    let dev = nvml.device0()?;
    f(nvml, dev)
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

pub fn read_gpu_vitals() -> Option<GpuVitals> {
    with_nvml(|nvml, dev| {
        let name = nvml.device_name(dev);
        let temp_c = nvml
            .sym::<unsafe extern "C" fn(NvmlDevice, c_uint, *mut c_uint) -> NvmlReturn>(
                c"nvmlDeviceGetTemperature",
            )
            .and_then(|f| {
                let mut t = 0;
                (unsafe { f(dev, 0, &mut t) } == NVML_SUCCESS).then_some(t)
            });
        let usage_pct = nvml
            .sym::<unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> NvmlReturn>(
                c"nvmlDeviceGetUtilizationRates",
            )
            .and_then(|f| {
                let mut util = NvmlUtilization { gpu: 0, memory: 0 };
                (unsafe { f(dev, &mut util) } == NVML_SUCCESS).then_some(util.gpu)
            });
        let (mem_used_mb, mem_total_mb) = nvml
            .sym::<unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> NvmlReturn>(
                c"nvmlDeviceGetMemoryInfo",
            )
            .and_then(|f| {
                let mut mem = NvmlMemory { total: 0, free: 0, used: 0 };
                (unsafe { f(dev, &mut mem) } == NVML_SUCCESS).then_some((
                    Some((mem.used / (1024 * 1024)) as u32),
                    Some((mem.total / (1024 * 1024)) as u32),
                ))
            })
            .unwrap_or((None, None));
        let power_w = nvml.get_u32(dev, c"nvmlDeviceGetPowerUsage").map(|mw| mw as f32 / 1000.0);

        Some(GpuVitals { name, usage_pct, mem_used_mb, mem_total_mb, temp_c, power_w })
    })
}

pub fn read_gpu_overclock() -> Option<GpuOverclock> {
    with_nvml(|nvml, dev| {
        let name = nvml.device_name(dev);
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
            power_draw_w: nvml.get_u32(dev, c"nvmlDeviceGetPowerUsage").map(|mw| mw as f32 / 1000.0),
            power_w: nvml.get_u32(dev, c"nvmlDeviceGetPowerManagementLimit").map(|mw| mw / 1000),
            power_default_w: nvml
                .get_u32(dev, c"nvmlDeviceGetPowerManagementDefaultLimit")
                .map(|mw| mw / 1000),
            power_min_w,
            power_max_w,
            core_offset_mhz: nvml.get_i32(dev, c"nvmlDeviceGetGpcClkVfOffset"),
            core_offset_min,
            core_offset_max,
            mem_offset_mhz: nvml.get_i32(dev, c"nvmlDeviceGetMemClkVfOffset"),
            persistence: nvml.get_u32(dev, c"nvmlDeviceGetPersistenceMode").map(|v| v != 0),
            pstate: nvml.get_u32(dev, c"nvmlDeviceGetPerformanceState").map(|p| format!("P{p}")),
            pcie_gen: nvml.get_u32(dev, c"nvmlDeviceGetCurrPcieLinkGeneration"),
            pcie_width: nvml.get_u32(dev, c"nvmlDeviceGetCurrPcieLinkWidth"),
            throttle_reasons,
        })
    })
}
