//! Unprivileged GPU/CPU overclocking & telemetry reader, plus rootd forwarding.
use crate::{nvml, root_client};
use skysworthlabs_common::root::RootCommand;
use skysworthlabs_common::{CpuOverclock, GpuTuning, OverclockView};
use std::fs;
use std::path::PathBuf;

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
        OverclockView { gpu: nvml::read_gpu_overclock(), cpu: self.read_cpu(), root: root_err }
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
        let cpuinfo = fs::read_to_string(self.proc.join("cpuinfo")).unwrap_or_default();
        let model = parse_cpu_model(&cpuinfo).unwrap_or_else(|| "Processor".into());
        let rapl = self.sys.join("class/powercap/intel-rapl:0");
        let pl1_w = read_uw(&rapl.join("constraint_0_power_limit_uw"));
        let pl1_max_w = read_uw(&rapl.join("constraint_0_max_power_limit_uw"));
        let pl2_w = read_uw(&rapl.join("constraint_1_power_limit_uw"));
        let reason = if pl1_w.is_some() {
            "CPU power cap is managed via Performance mode (Cool / Balanced / Performance); direct multiplier/undervolt tuning is disabled."
        } else {
            "Kernel RAPL powercap interface is not exposed on this processor."
        };
        CpuOverclock { model, pl1_w, pl1_max_w, pl2_w, supported: false, reason: reason.into() }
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
    nvml::decode_throttle_reasons(mask)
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
