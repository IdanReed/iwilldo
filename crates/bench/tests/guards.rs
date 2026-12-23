//! What the fixes in `docs/perf.md` gained, held in T1. No wall-clock
//! limits: a busy machine would fail them. Work is counted in allocations,
//! which don't vary with load; the one thing that doesn't allocate (a scan)
//! is held to CPU time, the best of several runs, with a wide margin.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use iwilldo_bench::harness::cpu_ms;
use iwilldo_bench::{Dataset, Names, SEED, dataset, remote_edits};
use iwilldo_core::Event;
use iwilldo_core::event::{NavEvent, PlanMode, PointerEvent};
use iwilldo_core::testing::{
    Shell, fixture_id, me_id, me_profile, noon, partner_profile, test_today,
};
use iwilldo_core::view_model::Phase;
use iwilldo_domain::search::SearchIndex;
use iwilldo_server::{AppState, Caller, Config, ManualClock};
use iwilldo_store::{ImportData, ServerStore, UserRecord};
use iwilldo_sync::SpaceReplica;

struct Counting;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call goes to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// One test at a time: the counter is the process's.
fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn allocations<T>(work: impl FnOnce() -> T) -> (u64, T) {
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    let out = work();
    (ALLOCATIONS.load(Ordering::Relaxed) - before, out)
}

fn data() -> Dataset {
    dataset(
        SEED,
        test_today(),
        &Names {
            personal: fixture_id(9_001),
            shared: fixture_id(9_002),
            me: me_profile(),
            partner: partner_profile(),
        },
    )
}

/// The core on the personal space, not started yet.
fn shell(data: &Dataset) -> Shell {
    let space = &data.personal;
    Shell::new()
        .with_space(space.info.id, &space.info.name, &[me_profile()])
        .with_changes(space.info.id, &space.changes)
}

/// Starting indexes every task for search once, not twice, and does little
/// else that grows with the data.
#[test]
fn a_start_indexes_each_space_once() {
    let _alone = alone();
    let data = data();
    let mut replica = SpaceReplica::new(data.personal.info.id);
    replica.apply_all(&data.personal.changes);
    let space = replica.materialize();
    let (index, _) = allocations(|| SearchIndex::build(&space));
    let (load, _) = allocations(|| replica.clone().materialize());
    let closed = shell(&data);
    let (start, shell) = allocations(|| closed.start());
    assert_eq!(shell.view().phase, Phase::Ready);
    println!("index {index}, load {load}, start {start}");
    assert!(
        start < index * 3 / 2 + load * 2,
        "a start made {start} allocations; an index takes {index}, a load {load}"
    );
}

/// ASCII titles without Markdown are indexed without the parser.
#[test]
fn indexing_a_plain_title_stays_cheap() {
    let _alone = alone();
    let data = data();
    let mut replica = SpaceReplica::new(data.personal.info.id);
    replica.apply_all(&data.personal.changes);
    let mut space = replica.materialize();
    for task in space.tasks.values_mut() {
        task.title = "Call the plumber before Friday".to_owned();
        task.description.clear();
    }
    let (index, _) = allocations(|| SearchIndex::build(&space));
    let per_task = index / space.tasks.len() as u64;
    println!("{per_task} allocations per task");
    assert!(per_task < 60, "{per_task} allocations per task");
}

/// A view and an edit do work for what they show, not for each row times
/// the whole space.
#[test]
fn a_view_and_an_edit_stay_within_their_cpu_time() {
    let _alone = alone();
    let mut shell = shell(&data()).start();
    shell.send(Event::Nav(NavEvent::SetPlanMode {
        mode: PlanMode::Month,
    }));
    let best = |mut work: Box<dyn FnMut() + '_>| {
        (0..7)
            .filter_map(|_| {
                let before = cpu_ms()?;
                work();
                Some(cpu_ms()? - before)
            })
            .min_by(f64::total_cmp)
    };
    let view = best(Box::new(|| drop(shell.view())));
    let edit = best(Box::new(|| {
        let vm = shell.view();
        let mut rows = vm.plan.days.iter().flat_map(|d| &d.list.rows);
        let row = rows.find(|r| r.draggable && !r.done).expect("a task");
        shell.send(Event::Pointer(PointerEvent::ToggleDone {
            row: row.row.clone(),
        }));
    }));
    // No CPU clock on this platform.
    let (Some(view), Some(edit)) = (view, edit) else {
        return;
    };
    println!("view {view:.1} ms, edit {edit:.1} ms");
    let limit = if cfg!(debug_assertions) { 110.0 } else { 8.0 };
    assert!(view < limit, "a month's view took {view:.1} ms of CPU");
    assert!(edit < 2.0 * limit, "an edit took {edit:.1} ms of CPU");
}

/// Only the first read of a space loads it; later ones take over what
/// changed, and searches share one index.
#[test]
fn a_second_server_read_does_not_load_the_space_again() {
    let _alone = alone();
    let data = data();
    let space = data.personal.info.id;
    let now = noon(data.today);
    let me = me_profile();
    let mut store = ServerStore::open_in_memory().expect("a store");
    store
        .import_dataset(&ImportData {
            users: vec![UserRecord {
                id: me.user,
                sub: None,
                username: "idan".to_owned(),
                email: me.email,
                name: me.name,
                color: me.color,
            }],
            spaces: vec![(data.personal.info.clone(), data.personal.changes.clone())],
            agents: Vec::new(),
        })
        .expect("imports");
    let config = Config::from_lookup(|k| match k {
        "IWILLDO_OIDC_ISSUER" => Some("http://127.0.0.1:9/".into()),
        "IWILLDO_OIDC_AUDIENCE" => Some("guard".into()),
        _ => None,
    })
    .expect("a config");
    let state = AppState::new(config, store, ManualClock::new(now).clock()).expect("a server");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    let caller = Caller::User { user: me_id() };
    let search = || {
        let read = rt
            .block_on(iwilldo_server::read_space(&state, &caller, space))
            .expect("reads");
        assert!(!read.search_index().search(&read, "garden", 20).is_empty());
    };
    let (first, ()) = allocations(search);
    let (second, ()) = allocations(search);
    let edits = remote_edits(1, &data.personal, data.today, now, 100);
    state
        .store()
        .apply_server_changes(space, &edits)
        .expect("applies");
    let (third, ()) = allocations(search);
    println!("first {first}, second {second}, after 100 changes {third}");
    assert!(second * 5 < first, "{second} allocations after {first}");
    assert!(third * 5 < first, "{third} allocations after {first}");
}
