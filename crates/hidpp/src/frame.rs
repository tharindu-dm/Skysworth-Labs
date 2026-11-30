//! HID++ 2.0 framing across wired (`0xFF`) and Unifying/Bolt wireless (`0x01..=0x06`) indices.

pub const LONG_REPORT: u8 = 0x11;
pub const LONG_LEN: usize = 20;
pub const MAX_PARAMS: usize = LONG_LEN - 4;
/// Report 0x12, used for bulk key colours.
pub const VERY_LONG_REPORT: u8 = 0x12;
pub const VERY_LONG_LEN: usize = 64;
/// Device index of a wired or BLE HOGP device.
pub const DEVICE_INDEX: u8 = 0xFF;
/// Tags our requests so replies to other programs and notifications are ignored.
pub const SOFTWARE_ID: u8 = 0x0B;

pub fn encode(feature_index: u8, function: u8, params: &[u8]) -> Option<[u8; LONG_LEN]> {
    encode_for(DEVICE_INDEX, feature_index, function, params)
}

pub fn encode_for(
    device_index: u8,
    feature_index: u8,
    function: u8,
    params: &[u8],
) -> Option<[u8; LONG_LEN]> {
    if params.len() > MAX_PARAMS {
        return None;
    }
    let mut report = [0; LONG_LEN];
    report[0] = LONG_REPORT;
    report[1] = device_index;
    report[2] = feature_index;
    report[3] = (function << 4) | SOFTWARE_ID;
    report[4..4 + params.len()].copy_from_slice(params);
    Some(report)
}

pub fn encode_very_long(feature_index: u8, function: u8, params: &[u8]) -> Option<[u8; VERY_LONG_LEN]> {
    encode_very_long_for(DEVICE_INDEX, feature_index, function, params)
}

pub fn encode_very_long_for(
    device_index: u8,
    feature_index: u8,
    function: u8,
    params: &[u8],
) -> Option<[u8; VERY_LONG_LEN]> {
    if params.len() > VERY_LONG_LEN - 4 {
        return None;
    }
    let mut report = [0; VERY_LONG_LEN];
    report[..4].copy_from_slice(&[
        VERY_LONG_REPORT,
        device_index,
        feature_index,
        (function << 4) | SOFTWARE_ID,
    ]);
    report[4..4 + params.len()].copy_from_slice(params);
    Some(report)
}

#[derive(Debug)]
pub enum Reply<'a> {
    Data(&'a [u8]),
    DeviceError(u8),
    Unrelated,
}

/// Decides whether `report` answers the request for wired `DEVICE_INDEX`.
pub fn classify(report: &[u8], feature_index: u8, function: u8) -> Reply<'_> {
    classify_for(report, DEVICE_INDEX, feature_index, function)
}

/// Decides whether `report` answers the request for `device_index`/`feature_index`/`function`.
pub fn classify_for(report: &[u8], device_index: u8, feature_index: u8, function: u8) -> Reply<'_> {
    let tag = (function << 4) | SOFTWARE_ID;
    if report.len() < 7 || !matches!(report[0], 0x10..=0x12) || report[1] != device_index {
        return Reply::Unrelated;
    }
    if report[2] == feature_index && report[3] == tag {
        return Reply::Data(&report[4..]);
    }
    // 0xFF is the HID++ 2.0 error marker, 0x8F the HID++ 1.0 one.
    if matches!(report[2], 0xFF | 0x8F) && report[3] == feature_index && report[4] == tag {
        return Reply::DeviceError(report[5]);
    }
    Reply::Unrelated
}
