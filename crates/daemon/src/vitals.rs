//! Unprivileged system telemetry for the Vitals page (zero subprocesses, multi-vendor sysfs).
use crate::{dbus, nvml};
use skysworthlabs_common::{CpuVitals, DriveHealth, GpuVitals, MemoryVitals, ProcessInfo, Vitals};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const PAGE_KB: u64 = 4;
const CPU_HWMON_CHIPS: &[&str] = &["coretemp", "k10temp", "zenpower", "cpu_thermal", "acpitz"];

pub struct VitalsReader {
    proc: PathBuf,
    sys: PathBuf,
    prev_cpu: Option<(u64, u64)>,
    prev_procs: HashMap<u32, u64>,
    stat_buf: String,
    mem_buf: String,
    proc_buf: String,
}

impl Default for VitalsReader {
    fn default() -> Self {
        Self::new("/proc".into(), "/sys".into())
    }
}

impl VitalsReader {
    pub fn new(proc: PathBuf, sys: PathBuf) -> Self {
        Self {
            proc,
            sys,
            prev_cpu: None,
            prev_procs: HashMap::new(),
            stat_buf: String::with_capacity(4096),
            mem_buf: String::with_capacity(4096),
            proc_buf: String::with_capacity(512),
        }
    }

    pub fn read(&mut self) -> Vitals {
        let (usage_pct, total_delta, cores) = self.read_cpu_usage();
        let cpu = CpuVitals {
            usage_pct,
            temp_c: find_cpu_temp_c(&self.sys),
            freq_mhz: self.read_cpu_freq_mhz(),
            cores,
        };
        let memory = self.read_memory();
        let gpu = read_any_gpu(&self.sys);
        let drives = self.read_drives();
        let processes = self.read_processes(total_delta);
        Vitals { cpu, gpu, memory, drives, processes }
    }

    fn read_cpu_usage(&mut self) -> (Option<f32>, u64, usize) {
        if !read_into(&self.proc.join("stat"), &mut self.stat_buf) {
            return (None, 0, 1);
        }
        let cores = self
            .stat_buf
            .lines()
            .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
            .count()
            .max(1);
        let Some((total, idle)) = self.stat_buf.lines().next().and_then(parse_cpu_stat_line) else {
            return (None, 0, cores);
        };
        let (usage, delta_total) = match self.prev_cpu {
            Some((pt, pi)) if total > pt => {
                let dt = total - pt;
                let di = idle.saturating_sub(pi);
                let busy = dt.saturating_sub(di);
                (Some((busy as f32 / dt as f32) * 100.0), dt)
            }
            _ => (None, 0),
        };
        self.prev_cpu = Some((total, idle));
        (usage, delta_total, cores)
    }

    fn read_cpu_freq_mhz(&self) -> Option<u32> {
        let cpufreq = self.sys.join("devices/system/cpu/cpufreq");
        if let Ok(entries) = fs::read_dir(&cpufreq) {
            let (mut sum, mut count) = (0u64, 0u64);
            for entry in entries.flatten() {
                let name = entry.file_name();
                if !name.to_string_lossy().starts_with("policy") {
                    continue;
                }
                if let Some(khz) = read_u64(&entry.path().join("scaling_cur_freq")) {
                    sum += khz;
                    count += 1;
                }
            }
            if let Some(avg) = sum.checked_div(count) {
                return Some((avg / 1000) as u32);
            }
        }
        let raw = read_u64(&self.sys.join("devices/system/cpu/cpu0/cpufreq/scaling_cur_freq"))?;
        Some((raw / 1000) as u32)
    }

    fn read_memory(&mut self) -> MemoryVitals {
        if read_into(&self.proc.join("meminfo"), &mut self.mem_buf) {
            parse_meminfo(&self.mem_buf)
        } else {
            MemoryVitals::default()
        }
    }

    fn read_drives(&self) -> Vec<DriveHealth> {
        let Ok(entries) = fs::read_dir(self.sys.join("block")) else {
            return Vec::new();
        };
        let mut drives = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("nvme") && !name.starts_with("sd") {
                continue;
            }
            let path = entry.path();
            let sectors = read_u64(&path.join("size")).unwrap_or(0);
            if sectors == 0 {
                continue;
            }
            let size_gb = (sectors * 512) / 1_000_000_000;
            let model = fs::read_to_string(path.join("device/model"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| name.clone());
            let kind = match fs::read_to_string(path.join("queue/rotational")).as_deref().map(str::trim) {
                Ok("1") => "HDD".to_string(),
                _ => "SSD".to_string(),
            };
            let trim_supported = read_u64(&path.join("queue/discard_max_bytes")).is_some_and(|v| v > 0);
            let smart = dbus::read_udisks_health(&name);
            let temp_c = read_nvme_temp(&path).or(smart.temp_c);
            drives.push(DriveHealth {
                name,
                model,
                kind,
                size_gb,
                temp_c,
                health: smart.health,
                wear_pct: smart.wear_pct,
                power_on_hours: smart.power_on_hours,
                power_cycles: smart.power_cycles,
                data_written_gb: smart.data_written_gb,
                unsafe_shutdowns: smart.unsafe_shutdowns,
                media_errors: smart.media_errors,
                trim_supported,
            });
        }
        drives.sort_by(|a, b| a.name.cmp(&b.name));
        drives
    }

    fn read_processes(&mut self, total_delta: u64) -> Vec<ProcessInfo> {
        let Ok(entries) = fs::read_dir(&self.proc) else {
            return Vec::new();
        };
        let mut next_procs = HashMap::with_capacity(self.prev_procs.len().max(64));
        let mut list = Vec::with_capacity(128);

        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_str) = fname.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            let stat_path = entry.path().join("stat");
            if !read_into(&stat_path, &mut self.proc_buf) {
                continue;
            }
            let Some((name, ticks, rss_pages)) = parse_proc_stat_ref(&self.proc_buf) else {
                continue;
            };
            next_procs.insert(pid, ticks);
            let cpu_pct = match (self.prev_procs.get(&pid), total_delta) {
                (Some(&prev), dt) if dt > 0 && ticks >= prev => {
                    ((ticks - prev) as f32 / dt as f32 * 100.0).min(100.0)
                }
                _ => 0.0,
            };
            let mem_mb = (rss_pages * PAGE_KB) / 1024;
            list.push((cpu_pct, mem_mb, pid, name.to_string()));
        }

        self.prev_procs = next_procs;
        list.sort_by(|a, b| {
            b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| b.1.cmp(&a.1))
        });
        list.truncate(8);
        list.into_iter()
            .map(|(cpu_pct, mem_mb, pid, name)| ProcessInfo { pid, name, cpu_pct, mem_mb })
            .collect()
    }
}

/// Discovers CPU temperature across Intel (`coretemp`), AMD (`k10temp`/`zenpower`), and ARM (`cpu_thermal`).
pub fn find_cpu_temp_c(sys: &Path) -> Option<u32> {
    let hwmon = sys.join("class/hwmon");
    let entries: Vec<PathBuf> = fs::read_dir(hwmon).ok()?.flatten().map(|e| e.path()).collect();
    for chip in CPU_HWMON_CHIPS {
        for dir in &entries {
            if fs::read_to_string(dir.join("name")).is_ok_and(|n| n.trim() == *chip) {
                if let Some(temp) = read_preferred_temp(dir) {
                    return Some(temp);
                }
            }
        }
    }
    None
}

fn read_preferred_temp(dir: &Path) -> Option<u32> {
    let mut fallback = None;
    for idx in 1..=8 {
        let input = dir.join(format!("temp{idx}_input"));
        let Some(raw) = read_u64(&input) else {
            continue;
        };
        let c = (raw / 1000) as u32;
        if fallback.is_none() {
            fallback = Some(c);
        }
        if let Ok(label) = fs::read_to_string(dir.join(format!("temp{idx}_label"))) {
            let l = label.trim();
            if l.starts_with("Package") || l == "Tctl" || l == "Tdie" {
                return Some(c);
            }
        }
    }
    fallback
}

fn read_any_gpu(sys: &Path) -> Option<GpuVitals> {
    if let Some(gpu) = nvml::read_gpu_vitals() {
        return Some(gpu);
    }
    read_sysfs_gpu(sys)
}

/// Reads AMD (`0x1002`) or Intel (`0x8086`) GPU vitals via DRM/hwmon sysfs when NVML is absent.
pub fn read_sysfs_gpu(sys: &Path) -> Option<GpuVitals> {
    let drm = fs::read_dir(sys.join("class/drm")).ok()?;
    for entry in drm.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with("card") || name_str.contains('-') {
            continue;
        }
        let dev = entry.path().join("device");
        let Ok(vendor) = fs::read_to_string(dev.join("vendor")) else {
            continue;
        };
        let vendor = vendor.trim();
        if vendor != "0x1002" && vendor != "0x8086" {
            continue;
        }
        let gpu_name = if vendor == "0x1002" { "AMD Radeon GPU" } else { "Intel GPU" }.to_string();
        let usage_pct = read_u64(&dev.join("gpu_busy_percent")).map(|v| v as u32);
        let mem_used_mb = read_u64(&dev.join("mem_info_vram_used")).map(|b| (b / (1024 * 1024)) as u32);
        let mem_total_mb = read_u64(&dev.join("mem_info_vram_total")).map(|b| (b / (1024 * 1024)) as u32);

        let mut temp_c = None;
        let mut power_w = None;
        if let Some(hwmon) =
            fs::read_dir(dev.join("hwmon")).ok().and_then(|mut d| d.next()).and_then(Result::ok)
        {
            let hpath = hwmon.path();
            temp_c = read_u64(&hpath.join("temp1_input")).map(|t| (t / 1000) as u32);
            power_w = read_u64(&hpath.join("power1_average"))
                .or_else(|| read_u64(&hpath.join("power1_input")))
                .map(|uw| uw as f32 / 1_000_000.0);
        }
        return Some(GpuVitals { name: gpu_name, usage_pct, mem_used_mb, mem_total_mb, temp_c, power_w });
    }
    None
}

fn read_into(path: &Path, buf: &mut String) -> bool {
    buf.clear();
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    file.read_to_string(buf).is_ok()
}

fn read_u64(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn read_nvme_temp(block_path: &Path) -> Option<u32> {
    let hwmon_dir = block_path.join("device/hwmon");
    let entry = fs::read_dir(hwmon_dir).ok()?.flatten().next()?;
    let raw = read_u64(&entry.path().join("temp1_input"))?;
    Some((raw / 1000) as u32)
}

pub fn parse_cpu_stat_line(line: &str) -> Option<(u64, u64)> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let mut total = 0u64;
    let mut idle = 0u64;
    let mut count = 0usize;
    for (idx, tok) in parts.enumerate() {
        let Ok(v) = tok.parse::<u64>() else {
            break;
        };
        total += v;
        if idx == 3 || idx == 4 {
            idle += v;
        }
        count += 1;
    }
    (count >= 4).then_some((total, idle))
}

pub fn parse_meminfo(text: &str) -> MemoryVitals {
    let (mut total_kb, mut avail_kb, mut swap_total_kb, mut swap_free_kb) = (0u64, 0u64, 0u64, 0u64);
    for line in text.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(kb) = rest.split_whitespace().next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match k {
            "MemTotal" => total_kb = kb,
            "MemAvailable" => avail_kb = kb,
            "SwapTotal" => swap_total_kb = kb,
            "SwapFree" => swap_free_kb = kb,
            _ => {}
        }
    }
    MemoryVitals {
        used_mb: total_kb.saturating_sub(avail_kb) / 1024,
        total_mb: total_kb / 1024,
        swap_used_mb: swap_total_kb.saturating_sub(swap_free_kb) / 1024,
        swap_total_mb: swap_total_kb / 1024,
    }
}

fn parse_proc_stat_ref(line: &str) -> Option<(&str, u64, u64)> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close <= open {
        return None;
    }
    let name = &line[open + 1..close];
    let rest = line.get(close + 2..)?;
    let (mut utime, mut stime, mut rss): (Option<u64>, Option<u64>, Option<u64>) = (None, None, None);
    for (idx, tok) in rest.split_whitespace().enumerate() {
        match idx {
            11 => utime = tok.parse().ok(),
            12 => stime = tok.parse().ok(),
            21 => {
                rss = tok.parse().ok();
                break;
            }
            _ => {}
        }
    }
    Some((name, utime? + stime?, rss?))
}

pub fn parse_proc_stat(line: &str) -> Option<(String, u64, u64)> {
    parse_proc_stat_ref(line).map(|(n, t, r)| (n.to_string(), t, r))
}

pub fn parse_nvidia_smi(output: &str) -> Option<GpuVitals> {
    let line = output.lines().find(|l| !l.trim().is_empty())?;
    let cols: Vec<&str> = line.split(',').map(str::trim).collect();
    if cols.len() < 6 {
        return None;
    }
    let num_u32 = |s: &str| -> Option<u32> { s.parse::<f32>().ok().map(|v| v.round() as u32) };
    Some(GpuVitals {
        name: cols[0].to_string(),
        temp_c: num_u32(cols[1]),
        usage_pct: num_u32(cols[2]),
        mem_used_mb: num_u32(cols[3]),
        mem_total_mb: num_u32(cols[4]),
        power_w: cols[5].parse::<f32>().ok(),
    })
}

/// Parses `busctl` `a{sv}` output from `NVMe.Controller.SmartGetAttributes` (kept for test compatibility).
pub fn parse_nvme_smart_attrs(output: &str) -> HashMap<String, u64> {
    let mut map = HashMap::new();
    let tokens: Vec<&str> = output.split_whitespace().collect();
    let mut i = 0;
    while i + 2 < tokens.len() {
        let tok = tokens[i];
        if tok.starts_with('"') && tok.ends_with('"') && tok.len() >= 2 {
            let key = &tok[1..tok.len() - 1];
            let kind = tokens[i + 1];
            if matches!(kind, "y" | "q" | "u" | "t" | "i" | "x") {
                if let Ok(val) = tokens[i + 2].parse::<u64>() {
                    map.insert(key.to_string(), val);
                }
                i += 3;
                continue;
            }
        }
        i += 1;
    }
    map
}

/// Parses `busctl` `a(ysqiiixxta{sv})` output from `Drive.Ata.SmartGetAttributes` (kept for test compatibility).
pub fn parse_ata_smart_attrs(output: &str) -> HashMap<String, u64> {
    let mut map = HashMap::new();
    let tokens: Vec<&str> = output.split_whitespace().collect();
    for i in 0..tokens.len() {
        let tok = tokens[i];
        if tok.starts_with('"') && tok.ends_with('"') && tok.len() >= 2 {
            let name = &tok[1..tok.len() - 1];
            if let Some(raw_tok) = tokens.get(i + 7) {
                if let Ok(raw) = raw_tok.parse::<u64>() {
                    map.insert(name.to_string(), raw);
                }
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cpu_stat_line() {
        let (total, idle) = parse_cpu_stat_line("cpu  100 0 50 800 50 0 0 0 0 0").unwrap();
        assert_eq!(total, 1000);
        assert_eq!(idle, 850);
    }

    #[test]
    fn parses_meminfo() {
        let mem = parse_meminfo(
            "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\nSwapTotal:       4194304 kB\nSwapFree:        3145728 kB\n",
        );
        assert_eq!(mem.total_mb, 16000);
        assert_eq!(mem.used_mb, 8000);
        assert_eq!(mem.swap_total_mb, 4096);
        assert_eq!(mem.swap_used_mb, 1024);
    }

    #[test]
    fn parses_proc_stat_with_spaces_in_name() {
        let mut fields = vec!["S"; 22];
        fields[11] = "150";
        fields[12] = "50";
        fields[21] = "1024";
        let sample = format!("1234 (Web Content (1)) {}", fields.join(" "));
        let (name, ticks, rss) = parse_proc_stat(&sample).unwrap();
        assert_eq!(name, "Web Content (1)");
        assert_eq!(ticks, 200);
        assert_eq!(rss, 1024);
    }

    #[test]
    fn parses_nvidia_smi_output() {
        let gpu =
            parse_nvidia_smi("NVIDIA GeForce RTX 3050 Ti Laptop GPU, 52.38, 12, 478, 4096, 5.48\n").unwrap();
        assert_eq!(gpu.name, "NVIDIA GeForce RTX 3050 Ti Laptop GPU");
        assert_eq!(gpu.temp_c, Some(52));
        assert_eq!(gpu.usage_pct, Some(12));
        assert_eq!(gpu.mem_used_mb, Some(478));
        assert_eq!(gpu.mem_total_mb, Some(4096));
        assert_eq!(gpu.power_w, Some(5.48));
    }

    #[test]
    fn discovers_amd_k10temp_and_sysfs_gpu() {
        let dir = std::env::temp_dir().join(format!("sl-vitals-amd-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sys = dir.join("sys");
        fs::create_dir_all(sys.join("class/hwmon/hwmon3")).unwrap();
        fs::write(sys.join("class/hwmon/hwmon3/name"), "k10temp\n").unwrap();
        fs::write(sys.join("class/hwmon/hwmon3/temp1_label"), "Tctl\n").unwrap();
        fs::write(sys.join("class/hwmon/hwmon3/temp1_input"), "61500\n").unwrap();
        assert_eq!(find_cpu_temp_c(&sys), Some(61));

        let card = sys.join("class/drm/card0/device");
        fs::create_dir_all(card.join("hwmon/hwmon4")).unwrap();
        fs::write(card.join("vendor"), "0x1002\n").unwrap();
        fs::write(card.join("gpu_busy_percent"), "42\n").unwrap();
        fs::write(card.join("mem_info_vram_used"), "1073741824\n").unwrap();
        fs::write(card.join("mem_info_vram_total"), "8589934592\n").unwrap();
        fs::write(card.join("hwmon/hwmon4/temp1_input"), "58000\n").unwrap();
        fs::write(card.join("hwmon/hwmon4/power1_average"), "75000000\n").unwrap();

        let gpu = read_sysfs_gpu(&sys).unwrap();
        assert_eq!(gpu.name, "AMD Radeon GPU");
        assert_eq!(gpu.usage_pct, Some(42));
        assert_eq!(gpu.mem_used_mb, Some(1024));
        assert_eq!(gpu.mem_total_mb, Some(8192));
        assert_eq!(gpu.temp_c, Some(58));
        assert_eq!(gpu.power_w, Some(75.0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn computes_cpu_delta_across_two_reads() {
        let dir = std::env::temp_dir().join(format!("sl-vitals-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let proc_dir = dir.join("proc");
        let sys_dir = dir.join("sys");
        fs::create_dir_all(&proc_dir).unwrap();
        fs::create_dir_all(&sys_dir).unwrap();
        fs::write(proc_dir.join("stat"), "cpu  100 0 0 900 0 0 0 0 0 0\ncpu0 50 0 0 450 0 0 0 0 0 0\n")
            .unwrap();
        fs::write(proc_dir.join("meminfo"), "MemTotal: 2048 kB\nMemAvailable: 1024 kB\n").unwrap();

        let mut reader = VitalsReader::new(proc_dir.clone(), sys_dir);
        let first = reader.read();
        assert_eq!(first.cpu.usage_pct, None);
        assert_eq!(first.cpu.cores, 1);

        fs::write(proc_dir.join("stat"), "cpu  150 0 0 950 0 0 0 0 0 0\ncpu0 75 0 0 475 0 0 0 0 0 0\n")
            .unwrap();
        let second = reader.read();
        assert_eq!(second.cpu.usage_pct, Some(50.0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_nvme_smart_attrs_output() {
        let sample = r#"a{sv} 6 "avail_spare" y 100 "percent_used" y 4 "total_data_written" t 4200000000000 "power_cycles" t 318 "unsafe_shutdowns" t 9 "media_errors" t 0"#;
        let attrs = parse_nvme_smart_attrs(sample);
        assert_eq!(attrs.get("percent_used"), Some(&4));
        assert_eq!(attrs.get("total_data_written"), Some(&4_200_000_000_000));
        assert_eq!(attrs.get("power_cycles"), Some(&318));
        assert_eq!(attrs.get("unsafe_shutdowns"), Some(&9));
        assert_eq!(attrs.get("media_errors"), Some(&0));
    }

    #[test]
    fn parses_ata_smart_attrs_output() {
        let sample = r#"a(ysqiiixxta{sv}) 1 12 "power-cycle-count" 50 100 100 0 245 1 245 0"#;
        let attrs = parse_ata_smart_attrs(sample);
        assert_eq!(attrs.get("power-cycle-count"), Some(&245));
    }
}
