//! GPU tuning against a pretend card that can refuse, lie, or lack a setting.
use skysworthlabs_common::root::RootResponse;
use skysworthlabs_common::GpuTuning;
use skysworthlabs_rootd::tuning::{Card, Ranges, Refused, Setting, Tuner, Values};
use skysworthlabs_rootd::{handle_line, power::Power, Controls};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct State {
    values: Values,
    locks: [Option<(u32, u32)>; 2],
    ranges: Ranges,
    /// Setting this fails, every time from the first.
    fails: Option<fn(Setting) -> bool>,
    unsupported: Option<fn(Setting) -> bool>,
    /// Says yes and does nothing.
    ignores: Option<fn(Setting) -> bool>,
    log: Vec<Setting>,
}

struct Pretend(Arc<Mutex<State>>);

impl Card for Pretend {
    fn values(&self) -> Values {
        self.0.lock().unwrap().values
    }
    fn ranges(&self) -> Ranges {
        self.0.lock().unwrap().ranges
    }
    fn set(&mut self, setting: Setting) -> Result<(), Refused> {
        let mut card = self.0.lock().unwrap();
        card.log.push(setting);
        if card.fails.is_some_and(|fails| fails(setting)) {
            return Err(Refused::Failed("Insufficient Permissions".into()));
        }
        if card.unsupported.is_some_and(|lacks| lacks(setting)) {
            return Err(Refused::Unsupported);
        }
        if card.ignores.is_some_and(|ignores| ignores(setting)) {
            return Ok(());
        }
        match setting {
            Setting::Persistence(on) => card.values.persistence = Some(on),
            Setting::PowerMw(mw) => card.values.power_mw = Some(mw),
            Setting::CoreOffset(mhz) => card.values.core_offset = Some(mhz),
            Setting::MemOffset(mhz) => card.values.mem_offset = Some(mhz),
            Setting::CoreLock(lock) => card.locks[0] = lock,
            Setting::MemLock(lock) => card.locks[1] = lock,
        }
        Ok(())
    }
}

/// A card another program already tuned a little.
const BEFORE: Values =
    Values { persistence: Some(true), power_mw: Some(80_500), core_offset: Some(30), mem_offset: Some(0) };

struct Bench {
    card: Arc<Mutex<State>>,
    run: PathBuf,
}

impl Bench {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let run = std::env::temp_dir().join(format!("skysworthlabs-gpu-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&run);
        fs::create_dir_all(&run).unwrap();
        let ranges = Ranges {
            power_mw: Some((5_000, 115_000)),
            default_power_mw: Some(95_000),
            core_offset: Some((-1000, 200)),
            mem_offset: Some((-2000, 6000)),
            core_max_mhz: Some(3105),
            mem_max_mhz: Some(8001),
        };
        let state = State {
            values: BEFORE,
            locks: [None; 2],
            ranges,
            fails: None,
            unsupported: None,
            ignores: None,
            log: Vec::new(),
        };
        Self { card: Arc::new(Mutex::new(state)), run }
    }
    /// As after a restart of the service: only the files are remembered.
    fn tuner(&self) -> Tuner {
        let card = Arc::clone(&self.card);
        Tuner::new(&self.run, Box::new(move || Ok(Box::new(Pretend(Arc::clone(&card))))))
    }
    fn card(&self) -> MutexGuard<'_, State> {
        self.card.lock().unwrap()
    }
    // Copies, so that no lock is held while the next one is taken.
    fn values(&self) -> Values {
        self.card().values
    }
    fn locks(&self) -> [Option<(u32, u32)>; 2] {
        self.card().locks
    }
    fn untouched(&self) {
        assert_eq!((self.values(), self.locks()), (BEFORE, [None; 2]));
        assert_eq!(fs::read_dir(&self.run).unwrap().count(), 0, "nothing is left to put back");
    }
}

fn tuning() -> GpuTuning {
    GpuTuning {
        core_offset_mhz: 100,
        mem_offset_mhz: 500,
        power_w: 100,
        locked_core_min_mhz: Some(210),
        locked_core_max_mhz: Some(2800),
        locked_mem_min_mhz: None,
        locked_mem_max_mhz: None,
        persistence: true,
    }
}

#[test]
fn tuning_is_set_and_reset_returns_the_earlier_values() {
    let bench = Bench::new();
    bench.tuner().apply(&tuning()).unwrap();
    let set = Values {
        persistence: Some(true),
        power_mw: Some(100_000),
        core_offset: Some(100),
        mem_offset: Some(500),
    };
    assert_eq!((bench.values(), bench.locks()), (set, [Some((210, 2800)), None]));

    // A second change must not take the first for the earlier values.
    bench.tuner().apply(&GpuTuning { core_offset_mhz: 50, ..tuning() }).unwrap();
    bench.tuner().reset().unwrap();
    bench.untouched();

    bench.card().log.clear();
    bench.tuner().reset().unwrap();
    assert!(bench.card().log.is_empty(), "nothing was changed since");
}

#[test]
fn a_failure_half_way_puts_everything_back() {
    let steps: [fn(Setting) -> bool; 4] = [
        |s| matches!(s, Setting::PowerMw(100_000)),
        |s| matches!(s, Setting::CoreOffset(100)),
        |s| matches!(s, Setting::MemOffset(500)),
        |s| matches!(s, Setting::CoreLock(Some(_))),
    ];
    for fails in steps {
        for ignores in [false, true] {
            let bench = Bench::new();
            match ignores {
                false => bench.card().fails = Some(fails),
                true => bench.card().ignores = Some(fails),
            }
            let result = bench.tuner().apply(&tuning());
            // A lock that was silently ignored cannot be noticed: no driver reports locks.
            if ignores && fails(Setting::CoreLock(Some((210, 2800)))) {
                assert!(result.is_ok());
                continue;
            }
            let error = result.unwrap_err();
            assert!(error.contains("put back"), "{error}");
            bench.untouched();
        }
    }
}

#[test]
fn a_failed_second_change_keeps_the_first() {
    let bench = Bench::new();
    bench.tuner().apply(&tuning()).unwrap();
    let first = bench.card().values;
    bench.card().fails = Some(|s| matches!(s, Setting::CoreLock(Some((300, _)))));
    let second = GpuTuning { power_w: 60, locked_core_min_mhz: Some(300), ..tuning() };
    assert!(bench.tuner().apply(&second).is_err());
    assert_eq!((bench.values(), bench.locks()[0]), (first, Some((210, 2800))));
    bench.card().fails = None;
    bench.tuner().reset().unwrap();
    bench.untouched();
}

#[test]
fn a_lock_made_by_another_program_stays() {
    let bench = Bench::new();
    let theirs = [Some((300, 1500)), Some((405, 5001))];
    bench.card().locks = theirs;
    let unlocked = GpuTuning { locked_core_min_mhz: None, locked_core_max_mhz: None, ..tuning() };
    bench.tuner().apply(&unlocked).unwrap();
    bench.tuner().reset().unwrap();
    assert_eq!((bench.values(), bench.locks()), (BEFORE, theirs));

    // Only the lock that was made here is taken away.
    bench.tuner().apply(&tuning()).unwrap();
    bench.tuner().reset().unwrap();
    assert_eq!(bench.locks(), [None, theirs[1]]);
}

#[test]
fn a_lock_that_got_stuck_is_removed_later() {
    let bench = Bench::new();
    // The second lock fails, and then the first cannot be taken back.
    bench.card().fails = Some(|s| matches!(s, Setting::MemLock(Some(_)) | Setting::CoreLock(None)));
    let both = GpuTuning { locked_mem_min_mhz: Some(405), locked_mem_max_mhz: Some(5001), ..tuning() };
    let error = bench.tuner().apply(&both).unwrap_err();
    assert!(error.contains("putting it back failed"), "{error}");
    assert_eq!(bench.locks()[0], Some((210, 2800)));
    bench.card().fails = None;
    bench.tuner().reset().unwrap();
    bench.untouched();
}

#[test]
fn nothing_is_built_on_an_unfinished_change() {
    let bench = Bench::new();
    // Fails before the lock is made, and the power limit cannot be taken back.
    bench.card().fails = Some(|s| matches!(s, Setting::MemOffset(500) | Setting::PowerMw(80_500)));
    assert!(bench.tuner().apply(&tuning()).unwrap_err().contains("putting it back failed"));
    // Nothing more is built on that until it is undone.
    bench.card().fails = None;
    bench.card().log.clear();
    assert!(bench.tuner().apply(&tuning()).unwrap_err().contains("undo it first"));
    assert!(bench.card().log.is_empty());
    assert_eq!(bench.locks(), [None; 2]);
    bench.tuner().reset().unwrap();
    bench.untouched();
}

#[test]
fn a_refused_lock_leaves_the_one_of_another_program() {
    let bench = Bench::new();
    let theirs = [Some((300, 1500)), None];
    bench.card().locks = theirs;
    bench.card().fails = Some(|s| matches!(s, Setting::CoreLock(Some(_))));
    assert!(bench.tuner().apply(&tuning()).is_err());
    assert_eq!((bench.values(), bench.locks()), (BEFORE, theirs));
}

#[test]
fn a_refused_lock_is_not_ours_even_if_the_rest_is_stuck() {
    let bench = Bench::new();
    let theirs = [Some((300, 1500)), Some((405, 5001))];
    bench.card().locks = theirs;
    // The core lock is refused, the memory lock never tried, and the power limit gets stuck.
    bench.card().fails = Some(|s| matches!(s, Setting::CoreLock(Some(_)) | Setting::PowerMw(80_500)));
    let both = GpuTuning { locked_mem_min_mhz: Some(500), locked_mem_max_mhz: Some(6000), ..tuning() };
    assert!(bench.tuner().apply(&both).unwrap_err().contains("putting it back failed"));
    bench.card().fails = None;
    bench.tuner().reset().unwrap();
    assert_eq!((bench.values(), bench.locks()), (BEFORE, theirs));
}

#[test]
fn undo_without_a_change_does_nothing() {
    let bench = Bench::new();
    bench.tuner().reset().unwrap();
    // Asking for what the card already has is no change either.
    let same = GpuTuning {
        core_offset_mhz: 30,
        mem_offset_mhz: 0,
        power_w: 80,
        locked_core_min_mhz: None,
        locked_core_max_mhz: None,
        ..tuning()
    };
    bench.tuner().apply(&same).unwrap();
    assert!(bench.card().log.is_empty());
    bench.untouched();
}

#[test]
fn a_record_that_cannot_be_finished_says_that_the_tuning_is_on() {
    let bench = Bench::new();
    let blocked = bench.run.join("gpu.part");
    let card = Arc::clone(&bench.card);
    // The folder in the way appears while the card is being changed.
    struct Blocks(Pretend, PathBuf);
    impl Card for Blocks {
        fn values(&self) -> Values {
            self.0.values()
        }
        fn ranges(&self) -> Ranges {
            self.0.ranges()
        }
        fn set(&mut self, setting: Setting) -> Result<(), Refused> {
            let _ = fs::create_dir(&self.1);
            self.0.set(setting)
        }
    }
    let path = blocked.clone();
    let open = move || Ok(Box::new(Blocks(Pretend(Arc::clone(&card)), path.clone())) as Box<dyn Card>);
    let error = Tuner::new(&bench.run, Box::new(open)).apply(&tuning()).unwrap_err();
    assert!(error.contains("is on"), "{error}");
    assert_eq!(bench.values().core_offset, Some(100));
    fs::remove_dir(blocked).unwrap();
    assert!(bench.tuner().apply(&tuning()).unwrap_err().contains("undo it first"));
    bench.tuner().reset().unwrap();
    bench.untouched();
}

#[test]
fn out_of_range_is_refused_not_adjusted() {
    let bench = Bench::new();
    for (wrong, says) in [
        (GpuTuning { core_offset_mhz: 201, ..tuning() }, "-250 to 200"),
        (GpuTuning { mem_offset_mhz: 1001, ..tuning() }, "-500 to 1000"),
        (GpuTuning { power_w: 24, ..tuning() }, "25 to 115"),
        (GpuTuning { power_w: 116, ..tuning() }, "25 to 115"),
        (GpuTuning { locked_core_max_mhz: Some(3106), ..tuning() }, "210 to 3105"),
        (GpuTuning { locked_core_min_mhz: Some(2900), ..tuning() }, "not lower"),
        (GpuTuning { locked_core_min_mhz: None, ..tuning() }, "positive min"),
        (
            GpuTuning { locked_mem_min_mhz: Some(0), locked_mem_max_mhz: Some(5000), ..tuning() },
            "positive min",
        ),
    ] {
        let error = bench.tuner().apply(&wrong).unwrap_err();
        assert!(error.contains(says), "{says}: {error}");
    }
    assert!(bench.card().log.is_empty());
    bench.untouched();
}

#[test]
fn odd_driver_answers_never_panic() {
    let bench = Bench::new();
    // Offsets wholly outside the cap, an inverted power range, a ceiling under the floor.
    bench.card().ranges = Ranges {
        core_offset: Some((300, 400)),
        power_mw: Some((300_000, 100_000)),
        core_max_mhz: Some(100),
        ..Ranges::default()
    };
    assert!(bench.tuner().apply(&tuning()).unwrap_err().contains("0 to 0"));
    let plain =
        GpuTuning { core_offset_mhz: 0, locked_core_min_mhz: None, locked_core_max_mhz: None, ..tuning() };
    assert!(bench.tuner().apply(&plain).unwrap_err().contains("locked at 300 W"));
}

#[test]
fn a_laptop_card_with_a_fixed_power_limit_can_still_be_tuned() {
    let bench = Bench::new();
    bench.card().ranges.power_mw = Some((45_000, 45_000));
    bench.card().values.power_mw = Some(45_000);
    bench.card().unsupported = Some(|s| matches!(s, Setting::PowerMw(_) | Setting::MemLock(_)));
    bench.tuner().apply(&GpuTuning { power_w: 45, ..tuning() }).unwrap();
    assert_eq!(bench.card().values.core_offset, Some(100));
    assert!(bench
        .tuner()
        .apply(&GpuTuning { power_w: 60, ..tuning() })
        .unwrap_err()
        .contains("locked at 45 W"));
    bench.tuner().reset().unwrap();
    assert_eq!(bench.card().values.core_offset, Some(30));

    // Nor does a driver that says nothing about power stand in the way.
    bench.card().ranges.power_mw = None;
    bench.card().values.power_mw = None;
    bench.tuner().apply(&GpuTuning { power_w: 60, ..tuning() }).unwrap();
}

#[test]
fn a_driver_that_hides_the_current_power_limit() {
    // As an RTX 3050 Ti laptop card answers: a range and a default, but no current limit.
    let bench = Bench::new();
    bench.card().ranges.power_mw = Some((1_000, 75_000));
    bench.card().ranges.default_power_mw = Some(60_000);
    bench.card().values.power_mw = None;
    bench.card().unsupported = Some(|s| matches!(s, Setting::PowerMw(_)));
    let at = |power_w| GpuTuning { power_w, ..tuning() };
    let error = bench.tuner().apply(&at(50)).unwrap_err();
    assert!(error.contains("power limit: not supported") && error.contains("put back"), "{error}");
    assert_eq!(bench.values().core_offset, Some(30));
    // The page sends the default along with every change.
    bench.tuner().apply(&at(60)).unwrap();
    assert_eq!(bench.values().core_offset, Some(100));
    bench.tuner().reset().unwrap();
    assert_eq!(bench.values().core_offset, Some(30));

    // Where the limit can be set after all, a later failure returns it to the default.
    bench.card().unsupported = None;
    bench.card().fails = Some(|s| matches!(s, Setting::CoreOffset(100)));
    bench.card().log.clear();
    assert!(bench.tuner().apply(&at(50)).is_err());
    let powers: Vec<_> =
        bench.card().log.iter().copied().filter(|s| matches!(s, Setting::PowerMw(_))).collect();
    assert_eq!(powers, [Setting::PowerMw(50_000), Setting::PowerMw(60_000)]);
}

#[test]
fn a_failed_reset_is_told_and_can_be_repeated() {
    let bench = Bench::new();
    bench.tuner().apply(&tuning()).unwrap();
    bench.card().fails = Some(|s| matches!(s, Setting::PowerMw(_)));
    let controls =
        Controls::new(Power::new(bench.run.join("sys"), bench.run.clone())).with_gpu(bench.tuner());
    let reply = handle_line("{\"v\":1,\"cmd\":\"reset_gpu_overclock\"}\n", &controls);
    assert!(matches!(&reply, RootResponse::Error(e) if e.contains("power limit")), "{reply:?}");
    assert_eq!(bench.card().values.core_offset, Some(30), "the rest was still tried");
    assert!(bench.tuner().apply(&tuning()).unwrap_err().contains("undo it first"));
    bench.card().fails = None;
    let reply = handle_line("{\"v\":1,\"cmd\":\"reset_gpu_overclock\"}\n", &controls);
    assert_eq!(reply, RootResponse::Done);
    bench.untouched();
}

#[test]
fn a_record_of_an_earlier_version_resets_to_the_defaults() {
    let bench = Bench::new();
    fs::write(bench.run.join("gpu.json"), "{\"active\":true}\n").unwrap();
    bench.tuner().reset().unwrap();
    let values = bench.card().values;
    assert_eq!((values.core_offset, values.power_mw), (Some(0), Some(95_000)));
    assert_eq!(values.persistence, Some(true), "nobody knows who switched it on");
    assert_eq!(fs::read_dir(&bench.run).unwrap().count(), 0);
}
