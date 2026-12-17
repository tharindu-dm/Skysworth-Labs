//! `skysworthlabs`: read-only inspection, backup and traffic recording.
use serde_json::{json, Value};
use skysworthlabs_common::root::FanMode;
use skysworthlabs_common::{call, AmbientMode, Command, PerfMode, Response};
use skysworthlabs_daemon::data_path;
use skysworthlabs_hidpp::backup;
use skysworthlabs_hidpp::device::Device;
use skysworthlabs_hidpp::hidraw::{self, DeviceNode, Hidraw};
use skysworthlabs_hidpp::transport::{Recording, Transport};
use skysworthlabs_hidpp::{dpi, onboard, rate};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: skysworthlabs <command>
  info               show both devices and their current settings (JSON)
  backup [dir]       copy onboard memory and settings from connected devices
  restore <dir>      write a device backup back to the matching device
  record <file>      like info, and save the raw device traffic
  root-status        check the root service, through the user service
  performance [cool|balanced|performance|powersave]
                     show system readings, or change the mode
  fan <auto|max>     hand the fans to the firmware, or run them at full speed
  network [on|off]   show Network Center, or turn it on or off
  vitals             show CPU, GPU, memory, drive health, and top processes (JSON)
  gear               show connected USB tree, displays, drives, Bluetooth, and input (JSON)
  headset [ambient <anc|transparency|normal>]
                     show Bluetooth headset state, or switch Soundcore ambient mode
  overclock          show GPU/CPU clocks, power limits, and overclocking state (JSON)
  settings           show battery health, firmware updates, scheduler, and settings (JSON)
  storage            show connected drives, mirror jobs, and backup snapshots (JSON)
  eject <dev>        safely unmount and power off an external drive (e.g. sda)";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let outcome = match args.as_slice() {
        ["info"] => info(),
        ["backup"] => default_backup_dir().and_then(backup_to),
        ["backup", dir] => backup_to(PathBuf::from(dir)),
        ["restore", dir] => restore(Path::new(dir)),
        ["record", file] => record(file),
        ["root-status"] => root_status(),
        ["performance"] => performance(Command::Performance),
        ["performance", "cool"] => performance(Command::SetMode { mode: PerfMode::Cool }),
        ["performance", "balanced"] => performance(Command::SetMode { mode: PerfMode::Balanced }),
        ["performance", "performance"] => performance(Command::SetMode { mode: PerfMode::Performance }),
        ["performance", "powersave"] => performance(Command::SetMode { mode: PerfMode::Powersave }),
        ["fan", "auto"] => performance(Command::SetFan { mode: FanMode::Auto }),
        ["fan", "max"] => performance(Command::SetFan { mode: FanMode::Max }),
        ["network"] => network(Command::Network),
        ["network", "on"] => network(Command::SetCenter { enabled: true }),
        ["network", "off"] => network(Command::SetCenter { enabled: false }),
        ["vitals"] => vitals(),
        ["gear"] => gear(),
        ["overclock"] => overclock(),
        ["settings"] => settings(),
        ["storage"] => storage(Command::Storage),
        ["eject", name] => storage(Command::EjectDrive { name: (*name).into() }),
        ["headset"] => headset(Command::Headset),
        ["headset", "ambient", "anc"] => {
            headset(Command::SetHeadsetAmbient { mode: AmbientMode::NoiseCancelling })
        }
        ["headset", "ambient", "transparency"] => {
            headset(Command::SetHeadsetAmbient { mode: AmbientMode::Transparency })
        }
        ["headset", "ambient", "normal"] => headset(Command::SetHeadsetAmbient { mode: AmbientMode::Normal }),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// One request to the user service, with a reason a person can act on if it is not there.
fn ask(command: Command) -> Result<Response> {
    use std::io::ErrorKind;
    Ok(call(command).map_err(|e| match e.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            "The Skysworth Labs service is not running. Start it with: systemctl --user enable --now skysworthlabsd.service (from a source checkout, run ./install)."
                .to_string()
        }
        _ => format!("Could not talk to the Skysworth Labs service: {e}"),
    })?)
}

fn performance(command: Command) -> Result<()> {
    match ask(command)? {
        Response::Performance(now) => {
            println!("{}", serde_json::to_string_pretty(&now)?);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn network(command: Command) -> Result<()> {
    match ask(command)? {
        Response::Network(now) => {
            println!("{}", serde_json::to_string_pretty(&now)?);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn vitals() -> Result<()> {
    match ask(Command::Vitals)? {
        Response::Vitals(now) => {
            println!("{}", serde_json::to_string_pretty(&now)?);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn gear() -> Result<()> {
    match ask(Command::Gear)? {
        Response::Gear(now) => {
            println!("{}", serde_json::to_string_pretty(&now)?);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn overclock() -> Result<()> {
    match ask(Command::Overclock)? {
        Response::Overclock(now) => {
            println!("{}", serde_json::to_string_pretty(&now)?);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn settings() -> Result<()> {
    match ask(Command::Settings)? {
        Response::Settings(now) => {
            println!("{}", serde_json::to_string_pretty(&now)?);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn storage(command: Command) -> Result<()> {
    match ask(command)? {
        Response::Storage(now) => {
            println!("{}", serde_json::to_string_pretty(&now)?);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn headset(command: Command) -> Result<()> {
    match ask(command)? {
        Response::Headset(now) => {
            println!("{}", serde_json::to_string_pretty(&now)?);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn root_status() -> Result<()> {
    match ask(Command::RootStatus)? {
        Response::Root(status) => {
            println!("version {}, protocol {}", status.version, status.protocol);
            Ok(())
        }
        Response::Unavailable { reason } | Response::Error(reason) => Err(reason.into()),
        _ => Err("unexpected reply".into()),
    }
}

fn devices() -> Result<Vec<DeviceNode>> {
    let nodes = hidraw::discover()?;
    if nodes.is_empty() {
        return Err("no supported Logitech device found".into());
    }
    Ok(nodes)
}

/// Current state of one device. A feature the device lacks is omitted; a
/// feature that fails to read is reported, not hidden.
fn describe<T: Transport>(device: &mut Device<T>) -> Result<Value> {
    let features = device.features()?;
    let firmware = device.firmware()?;
    let mut out = json!({
        "name": device.name()?,
        "unit_id": firmware.unit_id,
        "firmware": firmware.entities,
        "features": features.iter().map(|f| format!("{f:04X}")).collect::<Vec<_>>(),
    });
    if features.contains(&0x8060) {
        out["report_rate"] = json!({
            "current_ms": rate::current(device)?,
            "supported_ms": rate::supported(device)?,
        });
    }
    if features.contains(&0x2201) {
        let supported = dpi::supported(device)?;
        out["dpi"] = json!({
            "current": dpi::current(device)?,
            "min": supported.iter().min(),
            "max": supported.iter().max(),
        });
    }
    if features.contains(&0x8100) {
        out["onboard"] = onboard_state(device)?;
    }
    Ok(out)
}

fn onboard_state<T: Transport>(device: &mut Device<T>) -> Result<Value> {
    let d = onboard::description(device)?;
    let directory = onboard::parse_directory(&onboard::read_sector(device, 0, d.sector_size)?);
    let mut profiles = Vec::new();
    for (sector, enabled) in directory {
        let data = onboard::read_sector(device, sector, d.sector_size)?;
        let p = onboard::Profile::parse(&data, d.button_count).ok_or("profile too short")?;
        profiles.push(json!({
            "sector": sector,
            "enabled": enabled,
            "crc_ok": onboard::crc_ok(&data),
            "report_rate_ms": p.report_rate_ms,
            "dpi": p.dpi,
            "default_dpi_index": p.default_dpi_index,
            "shift_dpi_index": p.shift_dpi_index,
            "buttons": p.buttons.iter().map(|b| format!("{:08x}", u32::from_be_bytes(*b))).collect::<Vec<_>>(),
        }));
    }
    Ok(json!({
        "onboard_mode": onboard::is_onboard_mode(device)?,
        "active_sector": onboard::active_sector(device)?,
        "sector_count": d.sector_count,
        "sector_size": d.sector_size,
        "profile_format": d.profile_format,
        "buttons": d.button_count,
        "profiles": profiles,
    }))
}

fn info() -> Result<()> {
    let mut all = Vec::new();
    for node in devices()? {
        all.push(describe(&mut Device::new(Hidraw::open(&node)?))?);
    }
    println!("{}", serde_json::to_string_pretty(&all)?);
    Ok(())
}

fn record(file: &str) -> Result<()> {
    let mut log = String::new();
    for node in devices()? {
        let mut device = Device::new(Recording::new(Hidraw::open(&node)?));
        describe(&mut device)?;
        log.push_str(&format!("# {:04x}\n", node.product_id));
        for line in &device.transport().log {
            log.push_str(line);
            log.push('\n');
        }
    }
    std::fs::write(file, log)?;
    println!("wrote {file}");
    Ok(())
}

fn default_backup_dir() -> Result<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .ok_or("HOME is not set")?;
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    Ok(data_path(&data, "backups").join(seconds.to_string()))
}

fn backup_to(dir: PathBuf) -> Result<()> {
    for node in devices()? {
        let mut device = Device::new(Hidraw::open(&node)?);
        let state = describe(&mut device)?;
        let features = device.features().unwrap_or_default();
        let sectors = if features.contains(&0x8100) {
            let description = onboard::description(&mut device)?;
            backup::read_all_sectors(&mut device, &description)?
        } else {
            Vec::new()
        };
        let manifest = json!({
            "product_id": format!("{:04x}", node.product_id),
            "device": state,
            "sectors": sectors.iter().map(|s| json!({"number": s.number, "crc_ok": s.crc_ok})).collect::<Vec<_>>(),
        });
        let target = dir.join(format!("{:04x}", node.product_id));
        backup::write_to_dir(&target, &sectors, &serde_json::to_string_pretty(&manifest)?)?;
        println!("backed up {} sectors to {}", sectors.len(), target.display());
    }
    Ok(())
}

fn restore(dir: &Path) -> Result<()> {
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json"))?)?;
    // The CLI and the service record the unit ID in different places.
    let saved = manifest["unit_id"].as_str().or_else(|| manifest["device"]["unit_id"].as_str());
    let mut device = devices()?
        .into_iter()
        .filter_map(|node| Hidraw::open(&node).ok().map(Device::new))
        .find(|_| true)
        .ok_or("no supported HID++ device is connected")?;
    for node in devices()? {
        let mut candidate = Device::new(Hidraw::open(&node)?);
        if candidate.firmware().ok().map(|f| f.unit_id) == saved.map(str::to_string) {
            device = candidate;
            let description = onboard::description(&mut device)?;
            let active = onboard::active_sector(&mut device)?;
            let written = backup::restore(&mut device, &description, dir)?;
            if !written.is_empty() {
                onboard::activate(&mut device, active)?;
            }
            println!("restored sectors: {written:?}");
            return Ok(());
        }
    }
    let _ = &mut device;
    Err("this backup does not match any connected device".into())
}
