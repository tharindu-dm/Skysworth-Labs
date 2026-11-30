use skysworthlabs_hidpp::device::Device;
use skysworthlabs_hidpp::fake::FakeDevice;
use skysworthlabs_hidpp::lighting::{self, Effect, Rgb};
use skysworthlabs_hidpp::onboard;

const CYAN: Rgb = [0x00, 0xDC, 0xFF];

#[test]
fn decodes_the_effect_stored_on_the_real_mouse() {
    let blocks = lighting::profile_zones(&FakeDevice::new().sector(2)).unwrap();
    assert_eq!(blocks[0], Some(Effect::Breathe { color: CYAN, period_ms: 8000, brightness: 100 }));
}

#[test]
fn effect_blocks_round_trip() {
    for effect in [
        Effect::Off,
        Effect::Static { color: [1, 2, 3] },
        Effect::Breathe { color: CYAN, period_ms: 5000, brightness: 40 },
        Effect::Cycle { period_ms: 12000, brightness: 100 },
    ] {
        assert_eq!(Effect::decode(&effect.block()), Some(effect));
    }
}

#[test]
fn encodes_parameters_where_the_firmware_expects_them() {
    assert_eq!(Effect::Static { color: [1, 2, 3] }.block(), [0x01, 1, 2, 3, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        Effect::Breathe { color: [1, 2, 3], period_ms: 0x1234, brightness: 50 }.block(),
        [0x0A, 1, 2, 3, 0x12, 0x34, 0, 50, 0, 0, 0]
    );
    assert_eq!(
        Effect::Cycle { period_ms: 0x1234, brightness: 50 }.block(),
        [0x03, 0, 0, 0, 0, 0, 0x12, 0x34, 50, 0, 0]
    );
}

#[test]
fn unknown_stored_effects_are_not_guessed() {
    assert_eq!(Effect::decode(&[0x55; 11]), None);
}

#[test]
fn rejects_extreme_effect_values() {
    assert!(Effect::Cycle { period_ms: 10, brightness: 50 }.check().is_err());
    assert!(Effect::Cycle { period_ms: 5000, brightness: 0 }.check().is_err());
    assert!(Effect::Cycle { period_ms: 5000, brightness: 101 }.check().is_err());
    assert!(Effect::Cycle { period_ms: 5000, brightness: 100 }.check().is_ok());
}

#[test]
fn editing_profile_lighting_keeps_everything_else() {
    let before = FakeDevice::new().sector(2);
    let zones = [Effect::Static { color: [9, 8, 7] }, Effect::Off];
    let after = onboard::apply_lighting(&before, &zones).unwrap();
    assert!(onboard::crc_ok(&after));
    assert_eq!(after[..208], before[..208]);
    assert_eq!(after[230..254], before[230..254]);
    assert_eq!(lighting::profile_zones(&after).unwrap(), zones.map(Some));
}

#[test]
fn sets_a_keyboard_effect_using_the_index_the_device_reports() {
    let (keyboard, log) = FakeDevice::keyboard();
    let mut device = Device::new(keyboard);
    lighting::set_effect(&mut device, 0, &Effect::Cycle { period_ms: 5000, brightness: 100 }).unwrap();
    let sent = log.lock().unwrap();
    // zone 0, effect index 3 (Cycle is fourth in the G512's list), parameters, volatile
    assert_eq!(sent.effects, vec![vec![0, 3, 0, 0, 0, 0, 0, 0x13, 0x88, 100, 0, 0, 0, 0, 0, 0]]);
}

#[test]
fn paints_keys_in_batches_then_commits() {
    let (keyboard, log) = FakeDevice::keyboard();
    let keys: Vec<(u8, Rgb)> = (4..34).map(|id| (id, [id, 0, 0])).collect();
    lighting::set_keys(&mut Device::new(keyboard), &keys).unwrap();
    let sent = log.lock().unwrap();
    assert_eq!(sent.batches, vec![14, 14, 2]);
    assert_eq!(sent.keys.len(), 30);
    assert_eq!(sent.keys[&4], [4, 0, 0]);
    assert_eq!(sent.commits, 1);
}
