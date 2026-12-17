//! Persistent system D-Bus clients via `zbus` (UDisks2, BlueZ, PowerProfiles, fwupd).
//! Replaces `busctl`, `bluetoothctl`, `powerprofilesctl`, `udisksctl`, and `fwupdmgr` forks.
use skysworthlabs_common::FirmwareUpdate;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use zbus::blocking::fdo::{ObjectManagerProxy, PropertiesProxy};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

const SMART_CACHE_TTL: Duration = Duration::from_secs(30);
const FWUPD_CACHE_TTL: Duration = Duration::from_secs(3600);

#[derive(Debug, Default, Clone)]
pub struct UdisksSmart {
    pub health: Option<String>,
    pub wear_pct: Option<u8>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    pub data_written_gb: Option<u64>,
    pub unsafe_shutdowns: Option<u64>,
    pub media_errors: Option<u64>,
    pub temp_c: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct BluezDevice {
    pub mac: String,
    pub name: String,
    pub connected: bool,
    pub icon: Option<String>,
    pub uuids: Vec<String>,
    pub battery_pct: Option<u8>,
}

fn system_conn() -> Option<Connection> {
    static CONN: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();
    let lock = CONN.get_or_init(|| Mutex::new(Connection::system().ok()));
    let mut guard = lock.lock().ok()?;
    if guard.is_none() {
        *guard = Connection::system().ok();
    }
    guard.clone()
}

fn smart_cache() -> &'static Mutex<HashMap<String, (Instant, UdisksSmart)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, UdisksSmart)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn invalidate_smart_cache(block_name: Option<&str>) {
    if let Ok(mut map) = smart_cache().lock() {
        match block_name {
            Some(name) => {
                map.remove(name);
            }
            None => map.clear(),
        }
    }
}

fn val_u64(val: &OwnedValue) -> Option<u64> {
    match &**val {
        Value::U64(v) => Some(*v),
        Value::U32(v) => Some(u64::from(*v)),
        Value::U16(v) => Some(u64::from(*v)),
        Value::U8(v) => Some(u64::from(*v)),
        Value::I64(v) => u64::try_from(*v).ok(),
        Value::I32(v) => u64::try_from(*v).ok(),
        Value::I16(v) => u64::try_from(*v).ok(),
        _ => None,
    }
}

fn val_f64(val: &OwnedValue) -> Option<f64> {
    match &**val {
        Value::F64(v) => Some(*v),
        _ => None,
    }
}

fn val_bool(val: &OwnedValue) -> Option<bool> {
    match &**val {
        Value::Bool(v) => Some(*v),
        _ => None,
    }
}

fn val_str(val: &OwnedValue) -> Option<String> {
    match &**val {
        Value::Str(s) => Some(s.as_str().to_string()),
        _ => None,
    }
}

fn val_obj_path(val: &OwnedValue) -> Option<String> {
    match &**val {
        Value::ObjectPath(p) => Some(p.as_str().to_string()),
        _ => None,
    }
}

fn val_str_vec(val: &OwnedValue) -> Vec<String> {
    match &**val {
        Value::Array(arr) => arr
            .iter()
            .filter_map(|v| match v {
                Value::Str(s) => Some(s.as_str().to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn block_drive_object(conn: &Connection, block_name: &str) -> Option<String> {
    let block_path = format!("/org/freedesktop/UDisks2/block_devices/{block_name}");
    let props = PropertiesProxy::builder(conn)
        .destination("org.freedesktop.UDisks2")
        .ok()?
        .path(block_path)
        .ok()?
        .build()
        .ok()?;
    let iface = "org.freedesktop.UDisks2.Block".try_into().ok()?;
    let val = props.get(iface, "Drive").ok()?;
    let path = val_obj_path(&val)?;
    (path != "/" && !path.is_empty()).then_some(path)
}

/// Queries UDisks2 SMART health for `block_name` (`nvme0n1`, `sda`, ...) over D-Bus with a 30s TTL cache.
pub fn read_udisks_health(block_name: &str) -> UdisksSmart {
    if let Ok(cache) = smart_cache().lock() {
        if let Some((ts, cached)) = cache.get(block_name) {
            if ts.elapsed() < SMART_CACHE_TTL {
                return cached.clone();
            }
        }
    }

    let result = query_udisks_smart(block_name).unwrap_or_default();
    if let Ok(mut cache) = smart_cache().lock() {
        cache.insert(block_name.to_string(), (Instant::now(), result.clone()));
    }
    result
}

fn query_udisks_smart(block_name: &str) -> Option<UdisksSmart> {
    let conn = system_conn()?;
    let drive_obj = block_drive_object(&conn, block_name)?;
    let props_proxy = PropertiesProxy::builder(&conn)
        .destination("org.freedesktop.UDisks2")
        .ok()?
        .path(drive_obj.as_str())
        .ok()?
        .build()
        .ok()?;

    if block_name.starts_with("nvme") {
        let iface_str = "org.freedesktop.UDisks2.NVMe.Controller";
        let iface = iface_str.try_into().ok()?;
        let props = props_proxy.get_all(iface).ok()?;

        let warn = props.get("SmartCriticalWarning").and_then(val_u64);
        let poh = props.get("SmartPowerOnHours").and_then(val_u64);
        let pct_used_prop =
            props.get("SmartPercentageUsed").and_then(val_u64).and_then(|v| u8::try_from(v).ok());

        let attrs: HashMap<String, OwnedValue> =
            Proxy::new(&conn, "org.freedesktop.UDisks2", drive_obj.as_str(), iface_str)
                .ok()
                .and_then(|p| p.call("SmartGetAttributes", &(HashMap::<String, Value>::new(),)).ok())
                .unwrap_or_default();

        let attr_u64 = |k: &str| attrs.get(k).and_then(val_u64);
        let health = warn.map(|v| if v == 0 { "Healthy".into() } else { "Warning".into() });
        let wear_pct = attr_u64("percent_used").and_then(|v| u8::try_from(v).ok()).or(pct_used_prop);

        Some(UdisksSmart {
            health,
            wear_pct,
            power_on_hours: poh,
            power_cycles: attr_u64("power_cycles"),
            data_written_gb: attr_u64("total_data_written").map(|b| b / 1_000_000_000),
            unsafe_shutdowns: attr_u64("unsafe_shutdowns"),
            media_errors: attr_u64("media_errors"),
            temp_c: None,
        })
    } else {
        let iface_str = "org.freedesktop.UDisks2.Drive.Ata";
        let iface = iface_str.try_into().ok()?;
        let props = props_proxy.get_all(iface).ok()?;

        let failing = props.get("SmartFailing").and_then(val_bool);
        let pos = props.get("SmartPowerOnSeconds").and_then(val_u64);
        let bad = props.get("SmartNumBadSectors").and_then(val_u64);
        let temp_k = props.get("SmartTemperature").and_then(val_f64);

        type AtaRow = (u8, String, u16, i32, i32, i32, i64, i32, u64, HashMap<String, OwnedValue>);
        let rows: Vec<AtaRow> = Proxy::new(&conn, "org.freedesktop.UDisks2", drive_obj.as_str(), iface_str)
            .ok()
            .and_then(|p| p.call("SmartGetAttributes", &(HashMap::<String, Value>::new(),)).ok())
            .unwrap_or_default();
        let attrs: HashMap<String, u64> = rows.into_iter().map(|r| (r.1, r.8)).collect();

        let health = failing.map(|f| if !f { "Healthy".into() } else { "Failing".into() });
        let temp_c = temp_k.filter(|&k| k > 150.0).map(|k| (k - 273.15).round() as u32);
        let wear_pct = attrs
            .get("wear-leveling-count")
            .or_else(|| attrs.get("media-wearout-indicator"))
            .and_then(|&v| u8::try_from(100u64.saturating_sub(v)).ok());

        Some(UdisksSmart {
            health,
            wear_pct,
            power_on_hours: pos.map(|s| s / 3600),
            power_cycles: attrs.get("power-cycle-count").copied(),
            data_written_gb: None,
            unsafe_shutdowns: attrs.get("power-off-retract-count").copied(),
            media_errors: bad,
            temp_c,
        })
    }
}

pub fn udisks_mount(dev_path: &str) -> Result<(), String> {
    let block_name = dev_path.strip_prefix("/dev/").ok_or("invalid block device path")?;
    let conn = system_conn().ok_or("system D-Bus is unavailable")?;
    let obj_path = format!("/org/freedesktop/UDisks2/block_devices/{block_name}");
    let proxy =
        Proxy::new(&conn, "org.freedesktop.UDisks2", obj_path.as_str(), "org.freedesktop.UDisks2.Filesystem")
            .map_err(|e| format!("UDisks2 filesystem proxy error: {e}"))?;
    let opts: HashMap<&str, Value> = HashMap::new();
    let _mount_point: String =
        proxy.call("Mount", &(opts,)).map_err(|e| format!("UDisks2 mount failed: {e}"))?;
    invalidate_smart_cache(None);
    Ok(())
}

pub fn udisks_eject(drive_name: &str, mounted_part_devs: &[String], external: bool) -> Result<(), String> {
    let conn = system_conn().ok_or("system D-Bus is unavailable")?;
    let opts: HashMap<&str, Value> = HashMap::new();

    for part_dev in mounted_part_devs {
        let part_name = part_dev.strip_prefix("/dev/").unwrap_or(part_dev);
        let obj_path = format!("/org/freedesktop/UDisks2/block_devices/{part_name}");
        let proxy = Proxy::new(
            &conn,
            "org.freedesktop.UDisks2",
            obj_path.as_str(),
            "org.freedesktop.UDisks2.Filesystem",
        )
        .map_err(|e| format!("UDisks2 unmount proxy error: {e}"))?;
        let _: () =
            proxy.call("Unmount", &(opts.clone(),)).map_err(|e| format!("UDisks2 unmount failed: {e}"))?;
    }

    if external {
        if let Some(drive_obj) = block_drive_object(&conn, drive_name) {
            let proxy = Proxy::new(
                &conn,
                "org.freedesktop.UDisks2",
                drive_obj.as_str(),
                "org.freedesktop.UDisks2.Drive",
            )
            .map_err(|e| format!("UDisks2 drive proxy error: {e}"))?;
            let _: () =
                proxy.call("PowerOff", &(opts,)).map_err(|e| format!("UDisks2 power-off failed: {e}"))?;
        }
    }
    invalidate_smart_cache(Some(drive_name));
    Ok(())
}

/// Lists all paired/known BlueZ devices in one `GetManagedObjects` D-Bus call.
pub fn list_bluez_devices() -> Vec<BluezDevice> {
    let Some(conn) = system_conn() else {
        return Vec::new();
    };
    let Ok(om) = ObjectManagerProxy::builder(&conn)
        .destination("org.bluez")
        .and_then(|b| b.path("/"))
        .and_then(|b| b.build())
    else {
        return Vec::new();
    };
    let Ok(objects) = om.get_managed_objects() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (_path, ifaces) in objects {
        let Some(dev) = ifaces.get("org.bluez.Device1") else {
            continue;
        };
        let Some(mac) = dev.get("Address").and_then(val_str) else {
            continue;
        };
        let name = dev
            .get("Alias")
            .and_then(val_str)
            .or_else(|| dev.get("Name").and_then(val_str))
            .unwrap_or_else(|| mac.clone());
        let connected = dev.get("Connected").and_then(val_bool).unwrap_or(false);
        let icon = dev.get("Icon").and_then(val_str);
        let uuids = dev.get("UUIDs").map(val_str_vec).unwrap_or_default();
        let battery_pct = ifaces
            .get("org.bluez.Battery1")
            .and_then(|b| b.get("Percentage"))
            .and_then(val_u64)
            .and_then(|v| u8::try_from(v).ok());

        out.push(BluezDevice { mac, name, connected, icon, uuids, battery_pct });
    }
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then_with(|| a.name.cmp(&b.name)));
    out
}

pub fn get_power_profile() -> Result<String, String> {
    let conn = system_conn().ok_or("system D-Bus is unavailable")?;
    for (dest, path, iface) in [
        ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles", "net.hadess.PowerProfiles"),
        (
            "org.freedesktop.UPower.PowerProfiles",
            "/org/freedesktop/UPower/PowerProfiles",
            "org.freedesktop.UPower.PowerProfiles",
        ),
    ] {
        if let Ok(props) = PropertiesProxy::builder(&conn)
            .destination(dest)
            .and_then(|b| b.path(path))
            .and_then(|b| b.build())
        {
            if let Ok(iface_name) = iface.try_into() {
                if let Ok(val) = props.get(iface_name, "ActiveProfile") {
                    if let Some(s) = val_str(&val) {
                        return Ok(s);
                    }
                }
            }
        }
    }
    Err("PowerProfiles D-Bus service unavailable".into())
}

pub fn set_power_profile(profile: &str) -> Result<(), String> {
    let conn = system_conn().ok_or("system D-Bus is unavailable")?;
    let mut last_err = None;
    for (dest, path, iface) in [
        ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles", "net.hadess.PowerProfiles"),
        (
            "org.freedesktop.UPower.PowerProfiles",
            "/org/freedesktop/UPower/PowerProfiles",
            "org.freedesktop.UPower.PowerProfiles",
        ),
    ] {
        if let Ok(props) = PropertiesProxy::builder(&conn)
            .destination(dest)
            .and_then(|b| b.path(path))
            .and_then(|b| b.build())
        {
            if let Ok(iface_name) = iface.try_into() {
                match props.set(iface_name, "ActiveProfile", Value::from(profile)) {
                    Ok(()) => return Ok(()),
                    Err(e) => last_err = Some(e.to_string()),
                }
            }
        }
    }
    match last_err {
        Some(err) => Err(format!("could not set power profile to {profile}: {err}")),
        None => Err(format!("could not set power profile to {profile}: PowerProfiles D-Bus unavailable")),
    }
}

type FwupdEntry = (Instant, Vec<FirmwareUpdate>, Option<String>);

fn fwupd_cache() -> &'static Mutex<Option<FwupdEntry>> {
    static CACHE: OnceLock<Mutex<Option<FwupdEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Queries `org.freedesktop.fwupd` over D-Bus with a 1-hour TTL cache (zero `fwupdmgr` subprocess).
pub fn get_fwupd_updates() -> (Vec<FirmwareUpdate>, Option<String>) {
    if let Ok(guard) = fwupd_cache().lock() {
        if let Some((ts, updates, err)) = guard.as_ref() {
            if ts.elapsed() < FWUPD_CACHE_TTL {
                return (updates.clone(), err.clone());
            }
        }
    }

    let (updates, err) = query_fwupd_dbus();
    if let Ok(mut guard) = fwupd_cache().lock() {
        *guard = Some((Instant::now(), updates.clone(), err.clone()));
    }
    (updates, err)
}

fn query_fwupd_dbus() -> (Vec<FirmwareUpdate>, Option<String>) {
    let Some(conn) = system_conn() else {
        return (Vec::new(), Some("system D-Bus is unavailable".into()));
    };
    let Ok(proxy) = Proxy::new(&conn, "org.freedesktop.fwupd", "/", "org.freedesktop.fwupd") else {
        return (Vec::new(), Some("fwupd service is not available".into()));
    };
    let devices: Vec<HashMap<String, OwnedValue>> = match proxy.call("GetDevices", &()) {
        Ok(devs) => devs,
        Err(e) => return (Vec::new(), Some(format!("fwupd unavailable: {e}"))),
    };

    let mut updates = Vec::new();
    for dev in devices {
        let Some(dev_id) = dev.get("DeviceId").and_then(val_str) else {
            continue;
        };
        let dev_name = dev.get("Name").and_then(val_str).unwrap_or_else(|| "Device".into());
        let current = dev.get("Version").and_then(val_str).unwrap_or_default();
        let Ok(releases) =
            proxy.call::<_, _, Vec<HashMap<String, OwnedValue>>>("GetUpgrades", &(dev_id.as_str(),))
        else {
            continue;
        };
        if let Some(rel) = releases.first() {
            let latest = rel.get("Version").and_then(val_str).unwrap_or_default();
            let rel_name = rel.get("Name").and_then(val_str).unwrap_or_else(|| dev_name.clone());
            if !latest.is_empty() && latest != current {
                updates.push(FirmwareUpdate {
                    device: dev_name,
                    name: rel_name,
                    current_version: current,
                    latest_version: latest,
                });
            }
        }
    }
    (updates, None)
}
