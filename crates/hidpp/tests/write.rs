//! The write path, against a simulated mouse holding the real memory contents.
use skysworthlabs_hidpp::device::{Device, Error};
use skysworthlabs_hidpp::fake::FakeDevice;
use skysworthlabs_hidpp::onboard::{self, Profile, ProfileSettings};

const RATES: &[u8] = &[1, 2, 4, 8];

fn dpi() -> Vec<u16> {
    (100..=25600).step_by(50).collect()
}

fn settings() -> ProfileSettings {
    ProfileSettings {
        report_rate_ms: 2,
        dpi: [800, 1600, 3200, 0, 0],
        default_dpi_index: 1,
        shift_dpi_index: 0,
    }
}

#[test]
fn editing_changes_only_the_settings_and_reseals_the_crc() {
    let before = FakeDevice::new().sector(2);
    let after = onboard::apply_settings(&before, &settings(), RATES, &dpi()).unwrap();
    assert!(onboard::crc_ok(&after));
    let p = Profile::parse(&after, 11).unwrap();
    assert_eq!((p.report_rate_ms, p.dpi, p.default_dpi_index), (2, [800, 1600, 3200, 0, 0], 1));
    assert_eq!(after[13..254], before[13..254]);
}

#[test]
fn invalid_settings_are_refused() {
    let sector = FakeDevice::new().sector(2);
    let bad = [
        ProfileSettings { report_rate_ms: 3, ..settings() },
        ProfileSettings { dpi: [0; 5], ..settings() },
        ProfileSettings { dpi: [800, 0, 1600, 0, 0], ..settings() },
        ProfileSettings { dpi: [825, 1600, 3200, 0, 0], ..settings() },
        ProfileSettings { default_dpi_index: 3, ..settings() },
        ProfileSettings { shift_dpi_index: 4, ..settings() },
    ];
    for s in bad {
        assert!(onboard::apply_settings(&sector, &s, RATES, &dpi()).is_err(), "{s:?}");
    }
}

#[test]
fn a_corrupt_sector_cannot_be_edited() {
    let mut sector = FakeDevice::new().sector(2);
    sector[40] ^= 1;
    assert!(onboard::apply_settings(&sector, &settings(), RATES, &dpi()).is_err());
}

#[test]
fn writes_and_verifies_a_sector() {
    let mut device = Device::new(FakeDevice::new());
    let d = onboard::description(&mut device).unwrap();
    let new = onboard::apply_settings(&device.transport().sector(2), &settings(), RATES, &dpi()).unwrap();
    assert!(onboard::write_sector(&mut device, &d, 2, &new).unwrap());
    assert_eq!(device.transport().sector(2), new);
    // identical data is not written again, to spare the flash
    assert!(!onboard::write_sector(&mut device, &d, 2, &new).unwrap());
    assert_eq!(device.transport().writes(), 1);
}

#[test]
fn writes_a_sector_with_a_partial_last_chunk() {
    let mut device = Device::new(FakeDevice::with_sector_size(255));
    let d = onboard::description(&mut device).unwrap();
    let mut data = vec![0x42; 253];
    let crc = skysworthlabs_hidpp::crc::crc16(&data);
    data.extend_from_slice(&crc.to_be_bytes());
    onboard::write_sector(&mut device, &d, 3, &data).unwrap();
    assert_eq!(device.transport().sector(3), data);
}

#[test]
fn refuses_rom_wrong_size_and_bad_crc() {
    let mut device = Device::new(FakeDevice::new());
    let d = onboard::description(&mut device).unwrap();
    let good = device.transport().sector(2);
    let mut corrupt = good.clone();
    corrupt[0] ^= 1;
    for (sector, data) in [(0x0101, &good[..]), (16, &good[..]), (2, &good[..100]), (2, &corrupt[..])] {
        assert!(onboard::write_sector(&mut device, &d, sector, data).is_err(), "sector {sector}");
    }
    assert_eq!(device.transport().writes(), 0);
}

#[test]
fn reports_a_write_that_did_not_stick() {
    let mut mouse = FakeDevice::new();
    mouse.ignore_writes();
    let mut device = Device::new(mouse);
    let d = onboard::description(&mut device).unwrap();
    let new = onboard::apply_settings(&device.transport().sector(2), &settings(), RATES, &dpi()).unwrap();
    assert!(matches!(onboard::write_sector(&mut device, &d, 2, &new), Err(Error::Protocol(_))));
}

#[test]
fn switches_the_active_profile() {
    let mut device = Device::new(FakeDevice::new());
    onboard::activate(&mut device, 4).unwrap();
    assert_eq!(onboard::active_sector(&mut device).unwrap(), 4);
    assert!(onboard::is_onboard_mode(&mut device).unwrap());
}

mod restore {
    use super::*;
    use skysworthlabs_hidpp::backup::{read_all_sectors, restore, write_to_dir};

    fn backup_of(device: &mut Device<FakeDevice>, name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("skysworthlabs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let d = onboard::description(device).unwrap();
        let sectors = read_all_sectors(device, &d).unwrap();
        write_to_dir(&dir, &sectors, "{}").unwrap();
        dir
    }

    #[test]
    fn puts_changed_sectors_back() {
        let mut device = Device::new(FakeDevice::new());
        let dir = backup_of(&mut device, "restore");
        let d = onboard::description(&mut device).unwrap();
        let original = device.transport().sector(2);
        let new = onboard::apply_settings(&original, &settings(), RATES, &dpi()).unwrap();
        onboard::write_sector(&mut device, &d, 2, &new).unwrap();

        assert_eq!(restore(&mut device, &d, &dir).unwrap(), vec![2]);
        assert_eq!(device.transport().sector(2), original);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writes_nothing_if_any_backup_file_has_the_wrong_size() {
        let mut device = Device::new(FakeDevice::new());
        let dir = backup_of(&mut device, "truncated");
        let d = onboard::description(&mut device).unwrap();
        let new = onboard::apply_settings(&device.transport().sector(1), &settings(), RATES, &dpi()).unwrap();
        onboard::write_sector(&mut device, &d, 1, &new).unwrap();
        std::fs::write(dir.join("sector-0003.bin"), [0; 10]).unwrap();

        assert!(restore(&mut device, &d, &dir).is_err());
        assert_eq!(device.transport().writes(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
