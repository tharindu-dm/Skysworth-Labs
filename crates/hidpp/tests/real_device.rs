//! Regression tests against onboard memory read from the real G502 Hero.
use skysworthlabs_hidpp::onboard::{crc_ok, parse_directory, Profile};

const DIRECTORY: &[u8] = include_bytes!("fixtures/sector-0000.bin");
const PROFILE_2: &[u8] = include_bytes!("fixtures/sector-0002.bin");
const PROFILE_3: &[u8] = include_bytes!("fixtures/sector-0003.bin");

#[test]
fn real_directory_lists_five_enabled_profiles() {
    assert!(crc_ok(DIRECTORY));
    assert_eq!(parse_directory(DIRECTORY), (1..=5).map(|s| (s, true)).collect::<Vec<_>>());
}

#[test]
fn real_profiles_decode() {
    assert!(crc_ok(PROFILE_2) && crc_ok(PROFILE_3));
    let p = Profile::parse(PROFILE_2, 11).unwrap();
    assert_eq!((p.report_rate_ms, p.default_dpi_index), (1, 2));
    assert_eq!(p.dpi, [400, 800, 1600, 2400, 0]);
    assert_eq!(p.buttons[0], [0x80, 0x01, 0x00, 0x01]);
    assert_eq!(Profile::parse(PROFILE_3, 11).unwrap().report_rate_ms, 2);
}
