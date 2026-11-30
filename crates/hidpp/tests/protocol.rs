use skysworthlabs_hidpp::crc::crc16;
use skysworthlabs_hidpp::device::{Device, Error};
use skysworthlabs_hidpp::dpi::parse_dpi_list;
use skysworthlabs_hidpp::frame::{self, Reply};
use skysworthlabs_hidpp::hidraw::supports_long_reports;
use skysworthlabs_hidpp::onboard::{self, Description};
use skysworthlabs_hidpp::rate::parse_rates;
use skysworthlabs_hidpp::transport::MockTransport;

/// A 20-byte long reply as the device would send it.
fn reply(index: u8, func_sw: u8, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0x11, 0xFF, index, func_sw];
    r.extend_from_slice(data);
    r.resize(20, 0);
    r
}
const SW: u8 = frame::SOFTWARE_ID;

#[test]
fn crc_matches_ccitt_false_check_value() {
    assert_eq!(crc16(b"123456789"), 0x29B1);
}

#[test]
fn encodes_a_long_request() {
    let r = frame::encode(0x05, 0x2, &[0xAA, 0xBB]).unwrap();
    assert_eq!(r.len(), 20);
    assert_eq!(&r[..6], &[0x11, 0xFF, 0x05, 0x20 | SW, 0xAA, 0xBB]);
    assert!(r[6..].iter().all(|b| *b == 0));
}

#[test]
fn rejects_oversized_params() {
    assert!(frame::encode(1, 0, &[0; 17]).is_none());
}

#[test]
fn classifies_replies() {
    let ok = reply(5, 0x20 | SW, &[1, 2, 3]);
    assert!(matches!(frame::classify(&ok, 5, 2), Reply::Data(d) if d[..3] == [1, 2, 3]));
    let err = reply(0xFF, 5, &[0x20 | SW, 0x02]);
    assert!(matches!(frame::classify(&err, 5, 2), Reply::DeviceError(0x02)));
    // notification (software id 0), other feature, and an ordinary key report
    assert!(matches!(frame::classify(&reply(5, 0x20, &[]), 5, 2), Reply::Unrelated));
    assert!(matches!(frame::classify(&reply(6, 0x20 | SW, &[]), 5, 2), Reply::Unrelated));
    assert!(matches!(frame::classify(&[0x01, 0, 0, 0], 5, 2), Reply::Unrelated));
}

/// ROOT.getFeature reply that places a feature at `index`.
fn found(index: u8) -> Vec<u8> {
    reply(0, SW, &[index, 0, 0])
}

#[test]
fn looks_up_a_feature_once_and_skips_unrelated_reports() {
    let mut t = MockTransport::new();
    t.respond(vec![reply(5, 0x00, &[9]), found(7)]);
    t.respond(vec![reply(7, 0x10 | SW, &[0x02])]);
    t.respond(vec![reply(7, 0x10 | SW, &[0x04])]);
    let mut d = Device::new(t);
    assert_eq!(d.call(0x8060, 1, &[]).unwrap()[0], 0x02);
    assert_eq!(d.call(0x8060, 1, &[]).unwrap()[0], 0x04);
    let sent = d.transport().sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(&sent[0][..6], &[0x11, 0xFF, 0x00, SW, 0x80, 0x60]);
}

#[test]
fn missing_feature_is_unsupported() {
    let mut t = MockTransport::new();
    t.respond(vec![found(0)]);
    assert!(matches!(Device::new(t).call(0x2201, 0, &[]), Err(Error::Unsupported(0x2201))));
}

#[test]
fn silence_times_out() {
    let mut t = MockTransport::new();
    t.respond(vec![]);
    assert!(matches!(Device::new(t).call(0x2201, 0, &[]), Err(Error::Timeout)));
}

#[test]
fn device_error_is_reported() {
    let mut t = MockTransport::new();
    t.respond(vec![found(3)]);
    t.respond(vec![reply(0xFF, 3, &[SW, 0x05])]);
    assert!(matches!(Device::new(t).call(0x2201, 0, &[]), Err(Error::Device(0x05))));
}

#[test]
fn unplug_is_an_io_error() {
    let mut t = MockTransport::new();
    t.disconnect();
    assert!(matches!(Device::new(t).call(0x2201, 0, &[]), Err(Error::Io(_))));
}

#[test]
fn dangerous_features_are_never_sent() {
    for feature in [0x00C2, 0x1801, 0x1802, 0x1E00, 0x18A1, 0x1E22, 0x1EB0, 0x18B1] {
        let mut d = Device::new(MockTransport::new());
        assert!(matches!(d.call(feature, 0, &[]), Err(Error::Forbidden(f)) if f == feature));
        assert!(d.transport().sent().is_empty());
    }
}

#[test]
fn parses_a_dpi_range() {
    // 100, step 50 up to 25600
    let d = [0x00, 0x64, 0xE0, 0x32, 0x64, 0x00, 0x00, 0x00];
    let v = parse_dpi_list(&d).unwrap();
    assert_eq!((v[0], v[1], *v.last().unwrap(), v.len()), (100, 150, 25600, 511));
}

#[test]
fn parses_discrete_dpi_values_and_rejects_bad_ranges() {
    assert_eq!(parse_dpi_list(&[0x01, 0x90, 0x03, 0x20, 0, 0]).unwrap(), vec![400, 800]);
    assert!(parse_dpi_list(&[0xE0, 0x32, 0x64, 0x00, 0, 0]).is_none());
    assert!(parse_dpi_list(&[0x00, 0x64, 0xE0, 0x32]).is_none());
}

#[test]
fn parses_report_rate_bitmask() {
    assert_eq!(parse_rates(0x8B), vec![1, 2, 4, 8]);
}

#[test]
fn parses_onboard_description() {
    let raw = [1, 3, 1, 5, 2, 11, 16, 0x00, 0xFF, 0x0A, 0, 0, 0, 0, 0, 0];
    let d = Description::parse(&raw).unwrap();
    assert_eq!((d.memory_model, d.profile_count, d.button_count), (1, 5, 11));
    assert_eq!((d.sector_count, d.sector_size, d.has_gshift()), (16, 255, true));
}

#[test]
fn rejects_implausible_sector_size() {
    let raw = [1, 3, 1, 5, 2, 11, 16, 0x00, 0x08, 0x0A, 0, 0, 0, 0, 0, 0];
    assert!(Description::parse(&raw).is_none());
}

#[test]
fn reads_a_sector_whose_size_is_not_a_multiple_of_16() {
    let content: Vec<u8> = (0..255).map(|i| i as u8).collect();
    let mut t = MockTransport::new();
    t.respond(vec![found(9)]);
    for offset in (0..).step_by(16).take_while(|o| *o + 16 <= 255).chain([255 - 16]) {
        t.respond(vec![reply(9, 0x50 | SW, &content[offset..offset + 16])]);
    }
    let mut d = Device::new(t);
    assert_eq!(onboard::read_sector(&mut d, 0x0102, 255).unwrap(), content);
    let sent = d.transport().sent();
    assert_eq!(&sent[1][4..8], &[0x01, 0x02, 0x00, 0x00]);
    assert_eq!(&sent.last().unwrap()[4..8], &[0x01, 0x02, 0x00, 239]);
}

#[test]
fn verifies_sector_crc() {
    let mut s = vec![0xAB; 253];
    let c = crc16(&s);
    s.extend_from_slice(&c.to_be_bytes());
    assert!(onboard::crc_ok(&s));
    s[4] ^= 1;
    assert!(!onboard::crc_ok(&s));
    assert!(!onboard::crc_ok(&[1]));
}

#[test]
fn parses_profile_directory_until_terminator() {
    let dir = [0, 1, 1, 0, 0, 2, 0, 0, 0xFF, 0xFF, 0, 0];
    assert_eq!(onboard::parse_directory(&dir), vec![(1, true), (2, false)]);
}

#[test]
fn parses_profile_fields() {
    let mut s = vec![0xFF; 255];
    s[..3].copy_from_slice(&[2, 1, 0]);
    for (i, v) in [400u16, 800, 1600, 3200, 0].iter().enumerate() {
        s[3 + i * 2..5 + i * 2].copy_from_slice(&v.to_le_bytes());
    }
    s[32..36].copy_from_slice(&[0x80, 0x01, 0x00, 0x01]);
    let p = onboard::Profile::parse(&s, 11).unwrap();
    assert_eq!((p.report_rate_ms, p.default_dpi_index, p.shift_dpi_index), (2, 1, 0));
    assert_eq!(p.dpi, [400, 800, 1600, 3200, 0]);
    assert_eq!(p.buttons.len(), 11);
    assert_eq!(p.buttons[0], [0x80, 0x01, 0x00, 0x01]);
}

#[test]
fn recognises_vendor_long_report_descriptors() {
    // G502 vendor interface: usage page 0xFF00, report 0x11
    let g502 = [0x06, 0x00, 0xff, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x11, 0x75, 0x08, 0x95, 0x13, 0xc0];
    // G512 vendor interface: usage page 0xFF43
    let g512 = [0x06, 0x43, 0xff, 0x0a, 0x02, 0x06, 0xa1, 0x01, 0x85, 0x11, 0xc0];
    // ordinary keyboard that happens to use report id 0x11
    let kbd = [0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x85, 0x11, 0xc0];
    assert!(supports_long_reports(&g502));
    assert!(supports_long_reports(&g512));
    assert!(!supports_long_reports(&kbd));
    assert!(!supports_long_reports(&[0x06, 0x00]));
}

#[test]
fn reads_name_in_chunks() {
    let name = b"G502 HERO Gaming Mouse";
    let mut t = MockTransport::new();
    t.respond(vec![found(4)]);
    t.respond(vec![reply(4, SW, &[name.len() as u8])]);
    t.respond(vec![reply(4, 0x10 | SW, &name[..16])]);
    t.respond(vec![reply(4, 0x10 | SW, &name[16..])]);
    assert_eq!(Device::new(t).name().unwrap(), "G502 HERO Gaming Mouse");
}

#[test]
fn lists_features() {
    let mut t = MockTransport::new();
    t.respond(vec![found(1)]);
    t.respond(vec![reply(1, SW, &[2])]);
    t.respond(vec![reply(1, 0x10 | SW, &[0x00, 0x01, 0x00])]);
    t.respond(vec![reply(1, 0x10 | SW, &[0x22, 0x01, 0x00])]);
    assert_eq!(Device::new(t).features().unwrap(), vec![0x0000, 0x0001, 0x2201]);
}

#[test]
fn reads_unit_id_and_firmware() {
    let mut t = MockTransport::new();
    t.respond(vec![found(2)]);
    t.respond(vec![reply(2, SW, &[1, 0x0A, 0x0B, 0x0C, 0x0D])]);
    t.respond(vec![reply(2, 0x10 | SW, &[0, b'U', b'1', b' ', 0x27, 0x03, 0x00, 0x10])]);
    let f = Device::new(t).firmware().unwrap();
    assert_eq!(f.unit_id, "0A0B0C0D");
    assert_eq!(f.entities, vec!["U1 27.03.B0010".to_string()]);
}
