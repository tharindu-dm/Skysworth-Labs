use skysworthlabs_hidpp::backup::{read_all_sectors, write_to_dir, Sector};
use skysworthlabs_hidpp::crc::crc16;
use skysworthlabs_hidpp::device::{Device, Error};
use skysworthlabs_hidpp::frame::SOFTWARE_ID as SW;
use skysworthlabs_hidpp::onboard::Description;
use skysworthlabs_hidpp::transport::MockTransport;

fn reply(index: u8, func_sw: u8, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0x11, 0xFF, index, func_sw];
    r.extend_from_slice(data);
    r.resize(20, 0);
    r
}

fn description(sectors: u8, rom: u8) -> Description {
    Description::parse(&[1, 3, 1, 5, rom, 11, sectors, 0, 64, 0x0A]).unwrap()
}

fn sealed(fill: u8) -> Vec<u8> {
    let mut s = vec![fill; 62];
    let c = crc16(&s);
    s.extend_from_slice(&c.to_be_bytes());
    s
}

/// Scripts one full read of a 64-byte sector.
fn script_sector(t: &mut MockTransport, data: &[u8]) {
    for chunk in data.chunks(16) {
        t.respond(vec![reply(9, 0x50 | SW, chunk)]);
    }
}

#[test]
fn reads_writable_and_rom_sectors_twice_and_flags_crc() {
    let blank = vec![0xFF; 64];
    let mut t = MockTransport::new();
    t.respond(vec![reply(0, SW, &[9])]);
    for data in [sealed(1), blank.clone(), sealed(2)] {
        script_sector(&mut t, &data);
        script_sector(&mut t, &data);
    }
    let sectors = read_all_sectors(&mut Device::new(t), &description(2, 1)).unwrap();
    let summary: Vec<_> = sectors.iter().map(|s| (s.number, s.crc_ok)).collect();
    assert_eq!(summary, vec![(0, true), (1, false), (0x0101, true)]);
    assert_eq!(sectors[2].data, sealed(2));
}

#[test]
fn fails_when_two_reads_disagree() {
    let mut t = MockTransport::new();
    t.respond(vec![reply(0, SW, &[9])]);
    script_sector(&mut t, &sealed(1));
    script_sector(&mut t, &sealed(2));
    assert!(matches!(read_all_sectors(&mut Device::new(t), &description(1, 0)), Err(Error::Protocol(_))));
}

#[test]
fn writes_files_and_never_overwrites_a_backup() {
    let dir = std::env::temp_dir().join(format!("skysworthlabs-backup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let sectors = vec![Sector { number: 0x0101, data: vec![1, 2, 3], crc_ok: false }];
    write_to_dir(&dir, &sectors, "{}").unwrap();
    assert_eq!(std::fs::read(dir.join("sector-0101.bin")).unwrap(), vec![1, 2, 3]);
    assert_eq!(std::fs::read_to_string(dir.join("manifest.json")).unwrap(), "{}");
    assert!(write_to_dir(&dir, &sectors, "{}").is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}
