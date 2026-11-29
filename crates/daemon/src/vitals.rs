//! Unprivileged system telemetry for the Vitals page.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use strikelabs_common::{CpuVitals, DriveHealth, GpuVitals, MemoryVitals, ProcessInfo, Vitals};

const PAGE_KB: u64 = 4;

pub struct VitalsReader {
    proc: PathBuf,
    sys: PathBuf,
    prev_cpu: Option<(u64, u64)>,
    prev_procs: HashMap<u32, u64>,
}

impl Default for VitalsReader {
    fn default() -> Self {
        Self::new("/proc".into(), "/sys".into())
    }
}

impl VitalsReader {
    pub fn new(proc: PathBuf, sys: PathBuf) -> Self {
        Self { proc, sys, prev_cpu: None, prev_procs: HashMap::new() }
    }

    pub fn read(&mut self) -> Vitals {
        let (usage_pct, total_delta, cores) = self.read_cpu_usage();
        let cpu = CpuVitals {
            usage_pct,
            temp_c: self.read_hwmon_temp("coretemp"),
            freq_mhz: self.read_cpu_freq_mhz(),
            cores,
        };
        let memory = self.read_memory();
        let gpu = read_nvidia_gpu();
        let drives = self.read_drives();
        let processes = self.read_processes(total_delta);
        Vitals { cpu, gpu, memory, drives, processes }
    }

    fn read_cpu_usage(&mut self) -> (Option<f32>, u64, usize) {
        let Ok(text) = fs::read_to_string(self.proc.join("stat")) else {
            return (None, 0, 1);
        };
        let cores = text
            .lines()
            .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
            .count()
            .max(1);
        let Some((total, idle)) = text.lines().next().and_then(parse_cpu_stat_line) else {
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

    fn read_hwmon_temp(&self, chip: &str) -> Option<u32> {
        let dir = fs::read_dir(self.sys.join("class/hwmon"))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| fs::read_to_string(p.join("name")).is_ok_and(|n| n.trim() == chip))?;
        let raw: u32 = fs::read_to_string(dir.join("temp1_input")).ok()?.trim().parse().ok()?;
        Some(raw / 1000)
    }

    fn read_cpu_freq_mhz(&self) -> Option<u32> {
        let raw: u64 = fs::read_to_string(self.sys.join("devices/system/cpu/cpu0/cpufreq/scaling_cur_freq"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        Some((raw / 1000) as u32)
    }

    fn read_memory(&self) -> MemoryVitals {
        fs::read_to_string(self.proc.join("meminfo")).map(|t| parse_meminfo(&t)).unwrap_or_default()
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
            let sectors: u64 =
                fs::read_to_string(path.join("size")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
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
            let trim_supported = fs::read_to_string(path.join("queue/discard_max_bytes"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .is_some_and(|v| v > 0);
            let smart = read_udisks_health(&name);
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
        let mut next_procs = HashMap::new();
        let mut list = Vec::new();

        for entry in entries.flatten() {
            let pid_str = entry.file_name().to_string_lossy().into_owned();
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            let pdir = entry.path();
            let Ok(stat) = fs::read_to_string(pdir.join("stat")) else {
                continue;
            };
            let Some((name, ticks, rss_pages)) = parse_proc_stat(&stat) else {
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
            list.push(ProcessInfo { pid, name, cpu_pct, mem_mb });
        }

        self.prev_procs = next_procs;
        list.sort_by(|a, b| {
            b.cpu_pct
                .partial_cmp(&a.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.mem_mb.cmp(&a.mem_mb))
        });
        list.truncate(8);
        list
    }
}

fn read_nvme_temp(block_path: &Path) -> Option<u32> {
    let hwmon_dir = block_path.join("device/hwmon");
    let entry = fs::read_dir(hwmon_dir).ok()?.flatten().next()?;
    let raw: u32 = fs::read_to_string(entry.path().join("temp1_input")).ok()?.trim().parse().ok()?;
    Some(raw / 1000)
}

#[derive(Default)]
pub(crate) struct UdisksSmart {
    pub(crate) health: Option<String>,
    pub(crate) wear_pct: Option<u8>,
    pub(crate) power_on_hours: Option<u64>,
    pub(crate) power_cycles: Option<u64>,
    pub(crate) data_written_gb: Option<u64>,
    pub(crate) unsafe_shutdowns: Option<u64>,
    pub(crate) media_errors: Option<u64>,
    pub(crate) temp_c: Option<u32>,
}

/// Queries UDisks2 over `busctl` for NVMe/ATA health without root.
pub(crate) fn read_udisks_health(block_name: &str) -> UdisksSmart {
    let block_obj = format!("/org/freedesktop/UDisks2/block_devices/{block_name}");
    let out = Command::new("timeout")
        .args([
            "2",
            "busctl",
            "--system",
            "get-property",
            "org.freedesktop.UDisks2",
            &block_obj,
            "org.freedesktop.UDisks2.Block",
            "Drive",
        ])
        .output();
    let Ok(out) = out else {
        return UdisksSmart::default();
    };
    if !out.status.success() {
        return UdisksSmart::default();
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let Some(drive_obj) = stdout.split('"').nth(1) else {
        return UdisksSmart::default();
    };
    if drive_obj == "/" || drive_obj.is_empty() {
        return UdisksSmart::default();
    }
    if block_name.starts_with("nvme") {
        let iface = "org.freedesktop.UDisks2.NVMe.Controller";
        let warn = busctl_prop(drive_obj, iface, "SmartCriticalWarning");
        let poh = busctl_prop(drive_obj, iface, "SmartPowerOnHours");
        let attrs = busctl_call(drive_obj, iface, "SmartGetAttributes")
            .map(|s| parse_nvme_smart_attrs(&s))
            .unwrap_or_default();
        let health = warn.as_deref().and_then(|s| s.split_whitespace().nth(1)).map(|v| {
            if v == "0" {
                "Healthy".to_string()
            } else {
                "Warning".to_string()
            }
        });
        let wear_pct = attrs.get("percent_used").and_then(|&v| u8::try_from(v).ok()).or_else(|| {
            busctl_prop(drive_obj, iface, "SmartPercentageUsed")
                .as_deref()
                .and_then(|s| s.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u8>().ok())
        });
        UdisksSmart {
            health,
            wear_pct,
            power_on_hours: poh.as_deref().and_then(parse_busctl_u64),
            power_cycles: attrs.get("power_cycles").copied(),
            data_written_gb: attrs.get("total_data_written").map(|&b| b / 1_000_000_000),
            unsafe_shutdowns: attrs.get("unsafe_shutdowns").copied(),
            media_errors: attrs.get("media_errors").copied(),
            temp_c: None,
        }
    } else {
        let iface = "org.freedesktop.UDisks2.Drive.Ata";
        let failing = busctl_prop(drive_obj, iface, "SmartFailing");
        let pos = busctl_prop(drive_obj, iface, "SmartPowerOnSeconds");
        let bad = busctl_prop(drive_obj, iface, "SmartNumBadSectors");
        let temp = busctl_prop(drive_obj, iface, "SmartTemperature");
        let attrs = busctl_call(drive_obj, iface, "SmartGetAttributes")
            .map(|s| parse_ata_smart_attrs(&s))
            .unwrap_or_default();
        let health = failing.as_deref().and_then(|s| s.split_whitespace().nth(1)).map(|v| {
            if v == "false" {
                "Healthy".to_string()
            } else {
                "Failing".to_string()
            }
        });
        let temp_c = temp
            .as_deref()
            .and_then(|s| s.split_whitespace().nth(1))
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|&k| k > 150.0)
            .map(|k| (k - 273.15).round() as u32);
        UdisksSmart {
            health,
            wear_pct: attrs
                .get("wear-leveling-count")
                .or_else(|| attrs.get("media-wearout-indicator"))
                .and_then(|&v| u8::try_from(100u64.saturating_sub(v)).ok()),
            power_on_hours: pos.as_deref().and_then(parse_busctl_u64).map(|s| s / 3600),
            power_cycles: attrs.get("power-cycle-count").copied(),
            data_written_gb: None,
            unsafe_shutdowns: attrs.get("power-off-retract-count").copied(),
            media_errors: bad.as_deref().and_then(parse_busctl_u64),
            temp_c,
        }
    }
}

fn busctl_prop(obj: &str, iface: &str, prop: &str) -> Option<String> {
    let out = Command::new("timeout")
        .args(["2", "busctl", "--system", "get-property", "org.freedesktop.UDisks2", obj, iface, prop])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn busctl_call(obj: &str, iface: &str, method: &str) -> Option<String> {
    let out = Command::new("timeout")
        .args([
            "2",
            "busctl",
            "--system",
            "call",
            "org.freedesktop.UDisks2",
            obj,
            iface,
            method,
            "a{sv}",
            "0",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn parse_busctl_u64(s: &str) -> Option<u64> {
    s.split_whitespace().nth(1)?.parse::<u64>().ok()
}

/// Parses `busctl` `a{sv}` output from `NVMe.Controller.SmartGetAttributes`.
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

/// Parses `busctl` `a(ysqiiixxta{sv})` output from `Drive.Ata.SmartGetAttributes`.
pub fn parse_ata_smart_attrs(output: &str) -> HashMap<String, u64> {
    let mut map = HashMap::new();
    let tokens: Vec<&str> = output.split_whitespace().collect();
    // Each entry starts with: <id:u8> "<name>" <flags:u16> <val:i32> <worst:i32> <thresh:i32> <pretty:i64> <unit:i32> <raw:u64>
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

fn read_nvidia_gpu() -> Option<GpuVitals> {
    let out = Command::new("timeout")
        .args([
            "3",
            "nvidia-smi",
            "--query-gpu=name,temperature.gpu,utilization.gpu,memory.used,memory.total,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_nvidia_smi(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_cpu_stat_line(line: &str) -> Option<(u64, u64)> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|p| p.parse().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let total: u64 = vals.iter().sum();
    let idle = vals[3] + vals.get(4).copied().unwrap_or(0);
    Some((total, idle))
}

pub fn parse_meminfo(text: &str) -> MemoryVitals {
    let mut map = HashMap::new();
    for line in text.lines() {
        let Some((k, rest)) = line.split_once(':') else { continue };
        if let Some(kb) = rest.split_whitespace().next().and_then(|v| v.parse::<u64>().ok()) {
            map.insert(k, kb);
        }
    }
    let total_kb = *map.get("MemTotal").unwrap_or(&0);
    let avail_kb = *map.get("MemAvailable").unwrap_or(&0);
    let swap_total_kb = *map.get("SwapTotal").unwrap_or(&0);
    let swap_free_kb = *map.get("SwapFree").unwrap_or(&0);
    MemoryVitals {
        used_mb: total_kb.saturating_sub(avail_kb) / 1024,
        total_mb: total_kb / 1024,
        swap_used_mb: swap_total_kb.saturating_sub(swap_free_kb) / 1024,
        swap_total_mb: swap_total_kb / 1024,
    }
}

pub fn parse_proc_stat(line: &str) -> Option<(String, u64, u64)> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close <= open {
        return None;
    }
    let name = line[open + 1..close].to_string();
    let rest: Vec<&str> = line[close + 2..].split_whitespace().collect();
    let utime: u64 = rest.get(11)?.parse().ok()?;
    let stime: u64 = rest.get(12)?.parse().ok()?;
    let rss: u64 = rest.get(21)?.parse().ok()?;
    Some((name, utime + stime, rss))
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
        let line = "1234 (Web Content (1)) S 1 1234 1234 0 -1 4194304 0 0 0 0 150 50 0 0 20 0 1 0 100 0 0 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0";
        // field indices after ')': 0=S, 11=150, 12=50, 21=0? Wait let's construct exact 22+ fields
        let mut fields = vec!["S"; 22];
        fields[11] = "150";
        fields[12] = "50";
        fields[21] = "1024";
        let _ = line;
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
