//! The first NVIDIA card, through `libnvidia-ml.so.1`, which is loaded only when it is needed.
use crate::tuning::{Card, Ranges, Refused, Setting, Values};
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::ptr;

type NvmlReturn = c_uint;
type NvmlDevice = *mut c_void;

const NVML_SUCCESS: NvmlReturn = 0;
const NVML_ERROR_NOT_SUPPORTED: NvmlReturn = 3;
const NVML_CLOCK_GRAPHICS: c_uint = 0;
const NVML_CLOCK_MEM: c_uint = 2;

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

pub struct Nvidia {
    nvml: Nvml,
    device: NvmlDevice,
}

pub fn open() -> Result<Box<dyn Card>, String> {
    let nvml = Nvml::open()?;
    let device = nvml.device0()?;
    Ok(Box::new(Nvidia { nvml, device }))
}

impl Nvidia {
    /// Reads one number, if the driver has it.
    fn get<T: Default>(&self, name: &CStr) -> Option<T> {
        let get: unsafe extern "C" fn(NvmlDevice, *mut T) -> NvmlReturn = self.nvml.sym(name).ok()?;
        let mut value = T::default();
        // SAFETY: NVML writes one number of the type its documentation gives for `name`.
        (unsafe { get(self.device, &mut value) } == NVML_SUCCESS).then_some(value)
    }

    fn get_range<T: Default>(&self, name: &CStr) -> Option<(T, T)> {
        let get: unsafe extern "C" fn(NvmlDevice, *mut T, *mut T) -> NvmlReturn = self.nvml.sym(name).ok()?;
        let (mut low, mut high) = (T::default(), T::default());
        // SAFETY: as in `get`, with two numbers.
        (unsafe { get(self.device, &mut low, &mut high) } == NVML_SUCCESS).then_some((low, high))
    }

    fn max_clock(&self, clock: c_uint) -> Option<u32> {
        let get: unsafe extern "C" fn(NvmlDevice, c_uint, *mut c_uint) -> NvmlReturn =
            self.nvml.sym(c"nvmlDeviceGetMaxClockInfo").ok()?;
        let mut mhz = 0;
        // SAFETY: as in `get`.
        (unsafe { get(self.device, clock, &mut mhz) } == NVML_SUCCESS && mhz > 0).then_some(mhz)
    }

    fn put<T>(&self, name: &CStr, value: T) -> Result<(), Refused> {
        let set: unsafe extern "C" fn(NvmlDevice, T) -> NvmlReturn = self.function(name)?;
        // SAFETY: the callers pass the type NVML's documentation gives for `name`.
        self.check(unsafe { set(self.device, value) })
    }

    fn lock(&self, set: &CStr, reset: &CStr, range: Option<(u32, u32)>) -> Result<(), Refused> {
        // SAFETY: both signatures are those of NVML's documentation.
        let result = unsafe {
            match range {
                Some((low, high)) => {
                    let set: unsafe extern "C" fn(NvmlDevice, c_uint, c_uint) -> NvmlReturn =
                        self.function(set)?;
                    set(self.device, low, high)
                }
                None => {
                    let reset: unsafe extern "C" fn(NvmlDevice) -> NvmlReturn = self.function(reset)?;
                    reset(self.device)
                }
            }
        };
        self.check(result)
    }

    /// A function an older driver lacks is a setting it does not support.
    fn function<T>(&self, name: &CStr) -> Result<T, Refused> {
        self.nvml.sym(name).map_err(|_| Refused::Unsupported)
    }

    fn check(&self, result: NvmlReturn) -> Result<(), Refused> {
        match result {
            NVML_SUCCESS => Ok(()),
            NVML_ERROR_NOT_SUPPORTED => Err(Refused::Unsupported),
            other => Err(Refused::Failed(self.nvml.error_str(other))),
        }
    }
}

impl Card for Nvidia {
    fn values(&self) -> Values {
        Values {
            persistence: self.get::<c_uint>(c"nvmlDeviceGetPersistenceMode").map(|on| on != 0),
            power_mw: self.get::<c_uint>(c"nvmlDeviceGetPowerManagementLimit").filter(|mw| *mw > 0),
            core_offset: self.get::<c_int>(c"nvmlDeviceGetGpcClkVfOffset"),
            mem_offset: self.get::<c_int>(c"nvmlDeviceGetMemClkVfOffset"),
        }
    }

    fn ranges(&self) -> Ranges {
        Ranges {
            power_mw: self.get_range::<c_uint>(c"nvmlDeviceGetPowerManagementLimitConstraints"),
            default_power_mw: self
                .get::<c_uint>(c"nvmlDeviceGetPowerManagementDefaultLimit")
                .filter(|mw| *mw > 0),
            core_offset: self.get_range::<c_int>(c"nvmlDeviceGetGpcClkMinMaxVfOffset"),
            mem_offset: self.get_range::<c_int>(c"nvmlDeviceGetMemClkMinMaxVfOffset"),
            core_max_mhz: self.max_clock(NVML_CLOCK_GRAPHICS),
            mem_max_mhz: self.max_clock(NVML_CLOCK_MEM),
        }
    }

    fn set(&mut self, setting: Setting) -> Result<(), Refused> {
        match setting {
            Setting::Persistence(on) => self.put(c"nvmlDeviceSetPersistenceMode", c_uint::from(on)),
            Setting::PowerMw(mw) => self.put::<c_uint>(c"nvmlDeviceSetPowerManagementLimit", mw),
            Setting::CoreOffset(mhz) => self.put::<c_int>(c"nvmlDeviceSetGpcClkVfOffset", mhz),
            Setting::MemOffset(mhz) => self.put::<c_int>(c"nvmlDeviceSetMemClkVfOffset", mhz),
            Setting::CoreLock(range) => {
                self.lock(c"nvmlDeviceSetGpuLockedClocks", c"nvmlDeviceResetGpuLockedClocks", range)
            }
            Setting::MemLock(range) => {
                self.lock(c"nvmlDeviceSetMemoryLockedClocks", c"nvmlDeviceResetMemoryLockedClocks", range)
            }
        }
    }
}
