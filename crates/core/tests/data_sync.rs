//! Sync orchestration and the account against the fake server (ADR 0002
//! §Sync protocol, ADR 0003 §Behaviour "Sync"): push and pull, debounce,
//! convergence, token refresh and its races, 400/5xx/offline/lost
//! responses, the dataset and server-id outcomes, forbidden spaces, hints
//! and the shared desktop replica's feed.

use iwilldo_core::data::{self, keys, testing::*};
use iwilldo_core::effects::{AuthOperation, AuthResult, PlatformOperation, StoreOperation};
use iwilldo_core::event::{AppEvent, Event, SettingsEvent};
use iwilldo_core::view_model::{Phase, SyncState};
use iwilldo_domain::ids::inbox_project_id;
use iwilldo_domain::ops::{self, NewTask, TaskPatch};
use iwilldo_domain::{Field, Id, SpaceId, TaskField, TaskState, TemplateField, Write};
use iwilldo_sync::{Change, Hlc};

const SYNC_URL: &str = "https://iwilldo.svc.idanreed.com/api/v1/sync";

fn personal() -> SpaceId {
    fixture_id(0x5_0001)
}

fn shared() -> SpaceId {
    fixture_id(0x5_0002)
}

/// A server holding the fixture user's space, and a signed-in device that
/// already holds it.
fn setup() -> (Shell, FakeServer) {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let shell = Shell::new()
        .with_local_space("Personal")
        .signed_in()
        .start();
    (shell, server)
}

fn sync_posts(shell: &Shell) -> usize {
    shell.http_log.iter().filter(|r| r.url == SYNC_URL).count()
}

fn token_posts(shell: &Shell) -> usize {
    shell
        .http_log
        .iter()
        .filter(|r| r.url == TOKEN_ENDPOINT)
        .count()
}

fn rename(shell: &mut Shell, task: Id, title: &str) {
    let patch = TaskPatch {
        title: Some(title.to_owned()),
        ..TaskPatch::default()
    };
    shell.commit(None, |d, c| {
        ops::update_tasks(d, c, &[(task, patch)]).map(|w| ((), w))
    });
}

#[test]
fn signed_out_devices_never_sync() {
    let mut shell = Shell::new().with_local_space("Personal").start();
    shell.create_task("Read");
    shell.fire_timers();
    assert!(shell.http_log.is_empty());
    let sync = data::sync_vm(&shell.model);
    assert_eq!(sync.state, SyncState::SignedOut);
    assert!(sync.pending > 0);
    assert!(sync.label.starts_with("Sign in to sync · "));
}

#[test]
fn a_stored_session_syncs_at_start_and_listens() {
    let (mut shell, mut server) = setup();
    assert_eq!(sync_posts(&shell), 1);
    shell.serve(&mut server);
    // The inbox the device created reached the server; the outbox is acked.
    assert!(
        server
            .data(personal())
            .projects
            .contains_key(&inbox_project_id(personal()))
    );
    assert!(shell.store.outbox.is_empty());
    let sync = data::sync_vm(&shell.model);
    assert_eq!(sync.state, SyncState::Idle);
    assert_eq!(sync.label, "Synced just now");
    assert_eq!(sync.pending, 0);
    assert!(
        shell
            .platform_log
            .contains(&PlatformOperation::ListenEvents {
                url: "https://iwilldo.svc.idanreed.com/api/v1/events".to_owned(),
                bearer: "access-1".to_owned(),
            })
    );
    // `GET /api/v1/me` named the user.
    assert_eq!(data::me(&shell.model), Some(me_id()));
}

#[test]
fn a_local_edit_syncs_after_the_debounce() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    let task = shell.create_task("Buy milk");
    assert!(shell.http.is_empty(), "nothing before the debounce");
    assert!(shell.timer_millis().contains(&2_000));
    // Edits keep pushing the debounce out: only the last one fires.
    rename(&mut shell, task, "Buy oat milk");
    shell.fire_timers_of(2_000);
    assert_eq!(shell.http.len(), 1);
    shell.serve(&mut server);
    assert_eq!(server.data(personal()).tasks[&task].title, "Buy oat milk");
    assert!(shell.store.outbox.is_empty());
}

#[test]
fn a_trigger_during_a_round_runs_one_more_round_after_it() {
    let (mut shell, mut server) = setup();
    let posts_out = |s: &Shell| {
        s.http
            .iter()
            .filter(|r| r.operation.url == SYNC_URL)
            .count()
    };
    assert_eq!(posts_out(&shell), 1);
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    assert_eq!(posts_out(&shell), 1, "one round at a time");
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Syncing);
    shell.serve(&mut server);
    assert_eq!(sync_posts(&shell), 2);
}

#[test]
fn two_devices_converge_through_the_server() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(shared(), "Home", &[me_id(), partner_id()]);
    let mut a = Shell::new().with_shared_space("Home").signed_in().start();
    a.serve(&mut server);
    let mut b = Shell::new();
    b.store.node = 0x0777;
    b.platform.process_node = 0x0778;
    b.stored_session = Some(AuthSessionExt::partner(b.now_ms + 3_600_000));
    let mut b = b.start();
    b.serve(&mut server);
    assert_eq!(data::phase(&b.model), Phase::Ready);
    assert_eq!(b.space().name, "Home");
    assert!(b.space().members.len() == 2);

    let task = a.create_task("Plan trip");
    a.fire_timers_of(2_000);
    a.serve(&mut server);
    b.send(Event::App(AppEvent::ServerHint {
        space: shared().to_string(),
        seq: 999,
    }));
    b.serve(&mut server);
    assert_eq!(b.space().tasks[&task].title, "Plan trip");

    // Concurrent edits of different fields both survive; the same field
    // converges on one value.
    b.now_ms += 1_000;
    a.now_ms += 2_000;
    // The cores read their clocks (their minute tick): a's edit is the
    // later one by the clock, not by a tie-break between node ids.
    a.fire_timers_of(60_000);
    b.fire_timers_of(60_000);
    rename(&mut a, task, "Plan the trip");
    b.commit(None, |d, c| {
        ops::toggle_done(d, c, &[task]).map(|w| ((), w))
    });
    rename(&mut b, task, "Trip!");
    for _ in 0..2 {
        a.send(Event::Settings(SettingsEvent::SyncNow));
        a.serve(&mut server);
        b.send(Event::Settings(SettingsEvent::SyncNow));
        b.serve(&mut server);
    }
    let ta = &a.space().tasks[&task];
    let tb = &b.space().tasks[&task];
    assert_eq!(ta, tb);
    assert_eq!(ta.state, TaskState::Done);
    assert_eq!(ta.title, "Plan the trip", "the later stamp wins");
}

/// The partner's session.
struct AuthSessionExt;
impl AuthSessionExt {
    fn partner(expires_at: i64) -> iwilldo_core::effects::AuthSession {
        let mut s = session(expires_at);
        s.access_token = "partner-1".to_owned();
        s.email = "noa@example.com".to_owned();
        s.username = "noa".to_owned();
        s
    }
}

#[test]
fn a_user_without_spaces_gets_one_after_the_first_sync() {
    let mut server = FakeServer::new(noon(test_today()));
    let mut shell = Shell::new().start();
    assert_eq!(data::phase(&shell.model), Phase::Welcome);
    shell.sign_in_result = AuthResult::Session {
        session: session(shell.now_ms + 3_600_000),
    };
    shell.send(Event::Settings(SettingsEvent::SignIn));
    shell.serve(&mut server);
    assert_eq!(server.spaces.len(), 1);
    let space = server.spaces.values().next().unwrap().info.clone();
    assert_eq!(space.name, "Personal");
    assert_eq!(data::phase(&shell.model), Phase::Ready);
    assert_eq!(shell.space().name, "Personal");
    assert!(shell.space().inbox().is_some());
    // The device's inbox reached the server with the next round.
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert!(server.data(space.id).inbox().is_some());
}

#[test]
fn a_401_refreshes_once_and_retries_the_same_batch() {
    let (mut shell, mut server) = setup();
    // The server only takes the refreshed token now.
    server.tokens = [("access-2".to_owned(), me_id())].into();
    server.refresh = Some(json_response(
        200,
        &serde_json::json!({"access_token": "access-2", "refresh_token": "refresh-2", "expires_in": 300}),
    ));
    shell.serve(&mut server);
    assert_eq!(token_posts(&shell), 1);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    assert!(shell.store.outbox.is_empty());
    // The refreshed session is stored and the event stream re-opened.
    assert_eq!(
        shell.stored_session.as_ref().unwrap().access_token,
        "access-2"
    );
    assert_eq!(
        shell.stored_session.as_ref().unwrap().refresh_token,
        "refresh-2"
    );
    assert!(
        shell
            .platform_log
            .contains(&PlatformOperation::ListenEvents {
                url: "https://iwilldo.svc.idanreed.com/api/v1/events".to_owned(),
                bearer: "access-2".to_owned(),
            })
    );
}

/// The identity provider accepted the refresh, so the session is good: a
/// second 401 is the sync server refusing it (a misconfigured audience or
/// issuer, a server clock far off). The refresh token is kept, the status
/// says so, and the round is retried; fixing the server needs no sign-in
/// on any device (review M2 #6).
#[test]
fn a_401_after_the_refresh_keeps_the_session_and_retries() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    let task = shell.create_task("Keep me");
    server.tokens.clear();
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert_eq!(token_posts(&shell), 1, "one refresh, one retry");
    let sync = data::sync_vm(&shell.model);
    assert_eq!(sync.state, SyncState::Error);
    assert!(
        sync.label.starts_with("Server refused the session"),
        "{}",
        sync.label
    );
    let kept = shell.stored_session.as_ref().expect("the session is kept");
    assert_eq!(kept.refresh_token, "refresh-2", "the refreshed one");
    assert!(!shell.auth_log.contains(&AuthOperation::SignOut));
    assert!(!shell.platform_log.contains(&PlatformOperation::StopEvents));
    assert!(shell.space().tasks.contains_key(&task));
    assert!(!shell.store.outbox.is_empty());
    assert_eq!(data::phase(&shell.model), Phase::Ready);

    // The server is fixed; the backoff's retry syncs without a sign-in.
    server.tokens.insert("access-1".to_owned(), me_id());
    assert!(shell.timer_millis().contains(&30_000), "a retry is armed");
    shell.fire_timers_of(30_000);
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    assert!(shell.store.outbox.is_empty());
    assert!(server.data(personal()).tasks.contains_key(&task));
}

/// The same for a management call: an error, not a sign-out.
#[test]
fn a_401_after_the_refresh_on_a_settings_call_keeps_the_session() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    server.tokens.clear();
    shell.send(Event::Settings(SettingsEvent::CreateToken {
        name: "Claude".to_owned(),
    }));
    shell.serve(&mut server);
    assert!(shell.stored_session.is_some());
    assert!(!shell.auth_log.contains(&AuthOperation::SignOut));
    let settings = data::settings_vm(&shell.model);
    assert_eq!(
        settings.error.as_deref(),
        Some("The server refused the session; try again later")
    );
    assert_ne!(data::sync_vm(&shell.model).state, SyncState::SignedOut);
}

#[test]
fn a_refused_refresh_token_signs_out() {
    let (mut shell, mut server) = setup();
    server.tokens.clear();
    server.refresh = Some(json_response(
        400,
        &serde_json::json!({"error": "invalid_grant"}),
    ));
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::SignedOut);
    assert!(shell.stored_session.is_none());
}

#[test]
fn an_expiring_token_is_refreshed_before_the_round() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new().with_local_space("Personal");
    shell.stored_session = Some(session(shell.now_ms + 30_000));
    let mut shell = shell.start();
    // `/me` and the round both wait for one refresh.
    assert_eq!(shell.http.len(), 1);
    assert_eq!(shell.http[0].operation.url, TOKEN_ENDPOINT);
    shell.serve(&mut server);
    assert_eq!(
        token_posts(&shell),
        1,
        "/me and the round share one refresh"
    );
    assert!(shell.http_log.iter().all(|r| {
        r.url == TOKEN_ENDPOINT
            || r.headers.iter().any(|h| {
                h.name.eq_ignore_ascii_case("authorization") && h.value == "Bearer access-1"
            })
    }));
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
}

#[test]
fn concurrent_401s_share_one_refresh() {
    let (mut shell, mut server) = setup();
    // The round and /me are both out; both get 401.
    assert_eq!(shell.http.len(), 2);
    server.tokens = [("access-2".to_owned(), me_id())].into();
    server.refresh = Some(json_response(
        200,
        &serde_json::json!({"access_token": "access-2", "expires_in": 300}),
    ));
    shell.serve(&mut server);
    assert_eq!(token_posts(&shell), 1);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    assert_eq!(data::me(&shell.model), Some(me_id()));
}

#[test]
fn a_rejected_batch_is_an_error_without_a_retry_timer() {
    let (mut shell, mut server) = setup();
    shell.resolve_http(|r| {
        if r.url == SYNC_URL {
            status_response(400)
        } else {
            server.handle(r)
        }
    });
    let sync = data::sync_vm(&shell.model);
    assert_eq!(sync.state, SyncState::Error);
    assert!(sync.label.starts_with("The server rejected a change"));
    assert!(!shell.timer_millis().contains(&30_000));
    // The next edit tries again.
    shell.create_task("Again");
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
}

#[test]
fn server_errors_and_offline_back_off() {
    let (mut shell, mut server) = setup();
    shell.resolve_http(|r| {
        if r.url == SYNC_URL {
            status_response(503)
        } else {
            server.handle(r)
        }
    });
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Error);
    assert!(shell.timer_millis().contains(&30_000));
    shell.fire_timers_of(30_000);
    shell.resolve_http(|_| transport_error());
    let sync = data::sync_vm(&shell.model);
    assert_eq!(sync.state, SyncState::Offline);
    assert!(sync.label.starts_with("Offline"));
    assert!(shell.timer_millis().contains(&60_000), "doubles");
    shell.fire_timers_of(60_000);
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    assert!(shell.store.outbox.is_empty());
}

#[test]
fn a_lost_response_acks_nothing_and_the_next_round_resends() {
    let (mut shell, mut server) = setup();
    let outbox = shell.store.outbox.len();
    assert!(outbox > 0);
    // The request reached the server, but its answer never came back.
    let lost = shell.lose_http();
    for r in &lost {
        server.handle(r);
    }
    assert_eq!(shell.store.outbox.len(), outbox);
    // The round never finishes on its own; a transport error would end it.
    // Model the shell reporting the timeout.
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    assert!(shell.http.is_empty(), "still the same round");
    let syncs = server.syncs.len();
    // A new process (after the app was killed) re-sends everything.
    let mut again = Shell::new();
    again.store = shell.store.clone();
    again.stored_session = shell.stored_session.clone();
    let mut again = again.start();
    again.serve(&mut server);
    assert!(server.syncs.len() > syncs);
    assert!(again.store.outbox.is_empty());
    assert!(server.data(personal()).inbox().is_some());
}

#[test]
fn a_response_after_sign_out_never_touches_the_new_replica() {
    let (mut shell, mut server) = setup();
    // The round's POST is out; the user signs out and confirms.
    shell.send(Event::Settings(SettingsEvent::SignOut));
    assert!(data::confirm_dialog(&shell.model).is_some());
    let command = data::answer_confirm(&mut shell.model, true);
    shell.run(command);
    assert_eq!(data::phase(&shell.model), Phase::Welcome);
    assert!(shell.store.spaces.is_empty());
    assert!(shell.auth_log.contains(&AuthOperation::SignOut));
    assert!(shell.store_log.contains(&StoreOperation::Reset));
    // The old round's answer arrives: dropped.
    let applied_before = shell
        .store_log
        .iter()
        .filter(|op| matches!(op, StoreOperation::ApplyResponse { .. }))
        .count();
    shell.serve(&mut server);
    let applied_after = shell
        .store_log
        .iter()
        .filter(|op| matches!(op, StoreOperation::ApplyResponse { .. }))
        .count();
    assert_eq!(applied_before, applied_after);
    assert!(shell.store.spaces.is_empty());
    assert_eq!(data::phase(&shell.model), Phase::Welcome);
    // The user id is forgotten with the account.
    assert_eq!(
        shell.store.prefs.get(keys::ME).map(String::as_str),
        Some("")
    );
}

#[test]
fn a_new_dataset_replaces_the_replica_and_names_the_export() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    let mine = shell.create_task("Typed during the review");
    // The server is re-imported: a new dataset with other data.
    let mut fresh = FakeServer::new(server.now_ms);
    fresh.dataset_id = "dataset-2".to_owned();
    fresh.add_space(personal(), "Personal", &[me_id()]);
    let imported = fixture_id(0x7777);
    let space = personal();
    let mut seed = iwilldo_domain::SpaceData::new(space);
    seed.apply(&iwilldo_domain::ops::ensure_inbox(&seed, 1_000));
    let mut ids = FixedIds(vec![imported]);
    let mut ctx = iwilldo_domain::ops::Ctx {
        now_ms: 2_000,
        today: test_today(),
        actor: Default::default(),
        ids: &mut ids,
    };
    let created = ops::create_task(
        &seed,
        &mut ctx,
        NewTask {
            title: "Imported".into(),
            ..NewTask::default()
        },
    )
    .unwrap();
    let mut writes = ops::ensure_inbox(&iwilldo_domain::SpaceData::new(space), 1_000);
    writes.extend(created.writes);
    fresh.write(personal(), &stamp(writes, 5_000));
    let mut server = fresh;

    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    // Nothing from before the reset was re-sent to the new dataset.
    assert!(!server.data(personal()).tasks.contains_key(&mine));
    assert!(shell.space().tasks.contains_key(&imported));
    assert!(!shell.space().tasks.contains_key(&mine));
    let (path, exported) = &shell.store.exports[0];
    assert!(exported.iter().any(|(_, c)| c.id == mine));
    let toast = shell.toast().unwrap();
    assert!(toast.contains(path.as_str()), "{toast}");
    assert!(data::sync_vm(&shell.model).label.contains(path.as_str()));
    // The undo history belonged to the old replica.
    assert_eq!(shell.undo_depth(), (0, 0));
}

struct FixedIds(Vec<Id>);
impl iwilldo_domain::IdSource for FixedIds {
    fn next_id(&mut self) -> Id {
        self.0.remove(0)
    }
}

#[test]
fn a_restored_server_gets_everything_again() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    let task = shell.create_task("Important");
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    // The server is restored from a backup that predates the task.
    let mut restored = FakeServer::new(server.now_ms);
    restored.server_id = "server-2".to_owned();
    restored.add_space(personal(), "Personal", &[me_id()]);
    let mut server = restored;
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    shell.serve(&mut server);
    assert_eq!(server.data(personal()).tasks[&task].title, "Important");
    assert!(shell.store.outbox.is_empty());
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
}

#[test]
fn a_space_the_user_lost_is_dropped_with_a_toast() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    server.add_space(shared(), "Home", &[partner_id(), me_id()]);
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .with_pref(keys::SPACE, &shared().to_string())
        .signed_in()
        .start();
    shell.serve(&mut server);
    assert_eq!(shell.space_id(), shared());
    // The owner removes the user.
    server
        .spaces
        .get_mut(&shared())
        .unwrap()
        .info
        .members
        .retain(|m| m.user != me_id());
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    shell.serve(&mut server);
    assert_eq!(
        shell.toast().as_deref(),
        Some("You no longer have access to “Home”")
    );
    assert_eq!(shell.space_id(), personal());
    assert!(!shell.store.spaces.contains_key(&shared()));
}

#[test]
fn hints_sync_only_when_they_are_news() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    let posts = sync_posts(&shell);
    let cursor = server.spaces[&personal()].log.len() as u64;
    shell.send(Event::App(AppEvent::ServerHint {
        space: personal().to_string(),
        seq: cursor,
    }));
    assert_eq!(sync_posts(&shell), posts, "already there");
    shell.send(Event::App(AppEvent::ServerHint {
        space: personal().to_string(),
        seq: cursor + 1,
    }));
    assert_eq!(sync_posts(&shell), posts + 1);
    shell.serve(&mut server);
    // A space the device doesn't hold yet (a new membership).
    shell.send(Event::App(AppEvent::ServerHint {
        space: shared().to_string(),
        seq: 1,
    }));
    assert_eq!(sync_posts(&shell), posts + 2);
}

#[test]
fn another_process_writes_reach_this_one() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    // `iwilldo add` in another process wrote the shared replica.
    let task = fixture_id(0x4444);
    let space = personal();
    let section = iwilldo_domain::ids::inbox_section_id(space);
    let writes = vec![
        Write {
            id: task,
            field: Field::Task(TaskField::CreatedAt(shell.now_ms)),
        },
        Write {
            id: task,
            field: Field::Task(TaskField::Title("From the CLI".into())),
        },
        Write {
            id: task,
            field: Field::Task(TaskField::Home(iwilldo_domain::Home {
                section,
                key: "z".into(),
            })),
        },
    ];
    let changes = stamp(writes, shell.now_ms + 10);
    shell.store.handle(&StoreOperation::ApplyLocal {
        space,
        changes: changes.clone(),
        last_hlc: changes[0].hlc,
    });
    shell.send(Event::App(AppEvent::ReplicaChanged));
    assert_eq!(shell.space().tasks[&task].title, "From the CLI");
    // A reload marker (another process signed out or saw a new dataset):
    // everything is read again.
    shell.store.reload_seq = shell.store.local_seq + 1;
    shell.store.local_seq += 1;
    let loads = shell
        .store_log
        .iter()
        .filter(|op| **op == StoreOperation::Load)
        .count();
    shell.send(Event::App(AppEvent::ReplicaChanged));
    let loads_after = shell
        .store_log
        .iter()
        .filter(|op| **op == StoreOperation::Load)
        .count();
    assert_eq!(loads_after, loads + 1);
    assert!(shell.space().tasks.contains_key(&task));
}

/// The pending count is what a user calls changes (F2, C1's request): one
/// capture is one, however many registers it wrote; it comes from the
/// store, so changes another process of the replica queued count too, and
/// it drops to 0 once the round acked them.
#[test]
fn pending_counts_items_across_processes() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).pending, 0);
    let task = shell.create_task("One capture");
    assert!(shell.store.outbox.len() > 1, "several registers");
    let sync = data::sync_vm(&shell.model);
    assert_eq!(sync.pending, 1);
    assert!(sync.label.ends_with("· 1 change waiting"), "{}", sync.label);
    // Another process of the replica queues an edit of another task.
    let other = fixture_id(0x6061);
    let space = personal();
    let changes = stamp(
        vec![
            Write {
                id: other,
                field: Field::Task(TaskField::Title("From the CLI".into())),
            },
            Write {
                id: other,
                field: Field::Task(TaskField::CreatedAt(shell.now_ms)),
            },
        ],
        shell.now_ms + 5,
    );
    shell.store.handle(&StoreOperation::ApplyLocal {
        space,
        changes: changes.clone(),
        last_hlc: changes[0].hlc,
    });
    shell.send(Event::App(AppEvent::ReplicaChanged));
    assert_eq!(data::sync_vm(&shell.model).pending, 2);
    // Renaming the first again is still one item.
    rename(&mut shell, task, "One capture, renamed");
    assert_eq!(data::sync_vm(&shell.model).pending, 2);
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).pending, 0);
}

#[test]
fn a_full_outbox_is_pushed_in_batches_in_one_round() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    for i in 0..200 {
        shell.create_task(&format!("Task {i}"));
    }
    assert!(shell.store.outbox.len() > 500);
    let posts = sync_posts(&shell);
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert_eq!(sync_posts(&shell), posts + 2);
    assert!(shell.store.outbox.is_empty());
    assert_eq!(data::sync_vm(&shell.model).pending, 0);
}

#[test]
fn a_synced_template_generates_its_due_instances() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    // Another device creates a daily template, started yesterday.
    let template = fixture_id(0x6001);
    let section = iwilldo_domain::ids::inbox_section_id(personal());
    let yesterday = test_today().add_days(-1);
    let writes = vec![
        Write {
            id: template,
            field: Field::Template(TemplateField::CreatedAt(1_000)),
        },
        Write {
            id: template,
            field: Field::Template(TemplateField::Title("Stretch".into())),
        },
        Write {
            id: template,
            field: Field::Template(TemplateField::Rule("FREQ=DAILY".into())),
        },
        Write {
            id: template,
            field: Field::Template(TemplateField::Start(yesterday)),
        },
        Write {
            id: template,
            field: Field::Template(TemplateField::Checkpoint(yesterday)),
        },
        Write {
            id: template,
            field: Field::Template(TemplateField::Home(iwilldo_domain::Home {
                section,
                key: "V".into(),
            })),
        },
    ];
    server.write(personal(), &stamp(writes, shell.now_ms - 1_000));
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    shell.serve(&mut server);
    let instances: Vec<_> = shell
        .space()
        .tasks
        .values()
        .filter(|t| t.template.is_some_and(|l| l.template == template))
        .map(|t| t.template.unwrap().date)
        .collect();
    assert_eq!(instances.len(), 2, "yesterday's and today's: {instances:?}");
    // Generated registers carry the deterministic stamps.
    let today_id = iwilldo_domain::ids::instance_id(personal(), template, test_today());
    let queued: Vec<&Change> = shell
        .store
        .outbox
        .iter()
        .map(|(_, _, c)| c)
        .filter(|c| c.id == today_id)
        .collect();
    assert!(!queued.is_empty());
    assert!(queued.iter().all(|c| c.hlc == Hlc::generated(test_today())));
}

#[test]
fn a_background_sync_before_the_load_runs_once_the_account_is_read() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new().with_local_space("Personal").signed_in();
    shell.park_auth = true;
    shell.send(Event::App(AppEvent::BackgroundSync));
    let mut shell = shell.start();
    assert!(shell.http.is_empty());
    shell.resolve_auth();
    shell.serve(&mut server);
    assert_eq!(sync_posts(&shell), 1);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
}

#[test]
fn the_round_sends_every_held_space_with_its_cursor_and_the_ids() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    shell.serve(&mut server);
    let last = server.syncs.last().unwrap();
    assert_eq!(last.server_id, "server-1");
    assert_eq!(last.dataset_id, "dataset-1");
    assert_eq!(last.node, shell.store.node);
    assert_eq!(last.spaces.len(), 1);
    assert_eq!(
        last.spaces[0].cursor,
        server.spaces[&personal()].log.len() as u64
    );
}

#[test]
fn a_refresh_answered_after_sign_out_never_touches_the_next_session() {
    let mut shell = Shell::new().with_local_space("Personal");
    shell.stored_session = Some(session(shell.now_ms + 30_000));
    let mut shell = shell.start();
    // The refresh for the old session is out.
    assert_eq!(shell.http.len(), 1);
    assert_eq!(shell.http[0].operation.url, TOKEN_ENDPOINT);
    shell.send(Event::Settings(SettingsEvent::SignOut));
    let command = data::answer_confirm(&mut shell.model, true);
    shell.run(command);
    let stale = shell.lose_http();
    // Someone signs in again.
    let mut fresh = session(shell.now_ms + 3_600_000);
    fresh.access_token = "access-new".to_owned();
    shell.sign_in_result = AuthResult::Session { session: fresh };
    shell.send(Event::Settings(SettingsEvent::SignIn));
    let new_requests = shell.lose_http();
    assert!(new_requests.iter().all(|r| r.url != TOKEN_ENDPOINT));
    // Now the old refresh's answer would have arrived: it was for the old
    // account, so a later refresh can still start for the new one.
    assert_eq!(stale.len(), 1);
    assert_eq!(
        shell.stored_session.as_ref().unwrap().access_token,
        "access-new"
    );
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    assert!(
        shell.http.iter().all(|r| r.operation.url != TOKEN_ENDPOINT),
        "the new token is fresh: no refresh"
    );
}

#[test]
fn a_stale_refresh_reply_is_dropped() {
    let mut shell = Shell::new().with_local_space("Personal");
    shell.stored_session = Some(session(shell.now_ms + 30_000));
    let mut shell = shell.start();
    shell.send(Event::Settings(SettingsEvent::SignOut));
    let command = data::answer_confirm(&mut shell.model, true);
    shell.run(command);
    let mut fresh = session(shell.now_ms + 3_600_000);
    fresh.access_token = "access-new".to_owned();
    shell.sign_in_result = AuthResult::Session { session: fresh };
    shell.send(Event::Settings(SettingsEvent::SignIn));
    // The old refresh answers last, with tokens for the old account.
    shell.resolve_http(|r| {
        if r.url == TOKEN_ENDPOINT {
            json_response(
                200,
                &serde_json::json!({"access_token": "access-old", "expires_in": 300}),
            )
        } else {
            status_response(503)
        }
    });
    assert_eq!(
        shell.stored_session.as_ref().unwrap().access_token,
        "access-new"
    );
    assert_eq!(
        data::settings_vm(&shell.model).account,
        iwilldo_core::view_model::AccountVm::SignedIn {
            name: "idan".to_owned(),
            email: "idan@example.com".to_owned(),
            color: None,
        }
    );
}

#[test]
fn the_event_stream_follows_token_refreshes_unless_a_phone_is_in_the_background() {
    for (kind, expect_listen) in [
        (iwilldo_core::event::PlatformKind::Desktop, true),
        (iwilldo_core::event::PlatformKind::Android, false),
    ] {
        let mut server = FakeServer::new(noon(test_today()));
        server.add_space(personal(), "Personal", &[me_id()]);
        let mut shell = Shell::new()
            .with_kind(kind)
            .with_local_space("Personal")
            .signed_in()
            .start();
        shell.serve(&mut server);
        shell.send(Event::App(AppEvent::Background));
        // The server now wants a refreshed token.
        server.tokens = [("access-2".to_owned(), me_id())].into();
        server.refresh = Some(json_response(
            200,
            &serde_json::json!({"access_token": "access-2", "expires_in": 300}),
        ));
        shell.send(Event::App(AppEvent::BackgroundSync));
        shell.serve(&mut server);
        let listened = shell
            .platform_log
            .contains(&PlatformOperation::ListenEvents {
                url: "https://iwilldo.svc.idanreed.com/api/v1/events".to_owned(),
                bearer: "access-2".to_owned(),
            });
        assert_eq!(listened, expect_listen, "{kind:?}");
        assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    }
}

#[test]
fn a_round_sends_the_cursors_the_replica_file_holds() {
    let (mut shell, mut server) = setup();
    shell.serve(&mut server);
    // Another process of this profile synced since: the file's cursor is
    // ahead of this process's memory.
    let log_len = server.spaces[&personal()].log.len() as u64;
    server.write(
        personal(),
        &stamp(
            vec![Write {
                id: fixture_id(0x4545),
                field: Field::Folder(iwilldo_domain::FolderField::CreatedAt(1)),
            }],
            shell.now_ms,
        ),
    );
    shell.store.spaces.get_mut(&personal()).unwrap().0 = log_len + 1;
    shell.send(Event::Settings(SettingsEvent::SyncNow));
    shell.serve(&mut server);
    let last = server.syncs.last().unwrap();
    assert_eq!(last.spaces[0].cursor, log_len + 1);
    assert!(
        shell
            .store_log
            .contains(&StoreOperation::SyncRequest { limit: 500 })
    );
}

// ───────── a device clock days off, either way (review M1 #2, M2 #5) ─────────

const HOUR_MS: i64 = 3_600_000;

/// A device whose clock runs 3 days fast: the server refuses its stamps
/// with `clock_drift` and its time; the device re-stamps what it wrote
/// from that time, says its clock is ahead, retries once and syncs. Later
/// edits are stamped with the corrected clock, so they sync at once.
#[test]
fn a_device_clock_days_fast_restamps_and_syncs() {
    let (mut shell, mut server) = setup();
    server.clock_offset_ms = -72 * HOUR_MS;
    shell.serve(&mut server);
    let task = shell.create_task("From the future");
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert!(
        shell
            .store_log
            .iter()
            .any(|op| matches!(op, StoreOperation::Restamp { .. }))
    );
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    assert!(shell.store.outbox.is_empty());
    assert!(server.data(personal()).tasks.contains_key(&task));
    assert!(
        shell
            .toast()
            .is_some_and(|t| t.starts_with("This device's clock is 72 hours ahead")),
        "{:?}",
        shell.toast()
    );
    // What it wrote is stamped within the server's day now, the HLC too.
    let limit = server.now_ms + iwilldo_sync::MAX_CLOCK_DRIFT_MS;
    assert!(
        server.spaces[&personal()]
            .log
            .iter()
            .all(|c| c.hlc.wall_ms <= limit)
    );
    assert!(data::is_ready(&shell.model));
    // The next edit syncs in one round: one request, no re-stamp.
    let posts = sync_posts(&shell);
    let restamps = |s: &Shell| {
        s.store_log
            .iter()
            .filter(|op| matches!(op, StoreOperation::Restamp { .. }))
            .count()
    };
    let before = restamps(&shell);
    rename(&mut shell, task, "Still from the future");
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert_eq!(sync_posts(&shell), posts + 1);
    assert_eq!(restamps(&shell), before);
    assert_eq!(
        server.data(personal()).tasks[&task].title,
        "Still from the future"
    );
}

/// The undo history survives the re-stamp (its steps hold values).
#[test]
fn a_restamp_keeps_the_undo_history() {
    let (mut shell, mut server) = setup();
    server.clock_offset_ms = -72 * HOUR_MS;
    shell.serve(&mut server);
    let task = shell.create_task("Undo me later");
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert!(shell.space().tasks.contains_key(&task));
    shell.undo();
    assert!(!shell.space().tasks.contains_key(&task));
}

/// The reviewer's scenario (review M2 #5): the device's clock is 3 days
/// slow and it pulled a partner's edit stamped at the real time. Its own
/// edits still commit (the HLC moved past what it observed, and only the
/// server judges drift), they sync, and a toast says the clock is behind.
#[test]
fn a_device_clock_days_slow_still_edits_and_says_so() {
    let now = noon(test_today());
    let mut server = FakeServer::new(now);
    server.add_space(shared(), "Home", &[me_id(), partner_id()]);
    server.clock_offset_ms = 72 * HOUR_MS;
    let real = now + 72 * HOUR_MS;
    struct Ids(u128);
    impl iwilldo_domain::IdSource for Ids {
        fn next_id(&mut self) -> Id {
            self.0 += 1;
            fixture_id(self.0)
        }
    }
    let mut ids = Ids(0x8000);
    let mut ctx = ops::Ctx {
        now_ms: real,
        today: test_today(),
        actor: iwilldo_domain::Creator {
            user: Some(partner_id()),
            agent: None,
        },
        ids: &mut ids,
    };
    let mut data = server.data(shared());
    let inbox = ops::ensure_inbox(&data, real);
    data.apply(&inbox);
    let created = ops::create_task(
        &data,
        &mut ctx,
        NewTask {
            title: "Partner's".into(),
            ..NewTask::default()
        },
    )
    .unwrap();
    let mut all = inbox;
    all.extend(created.writes);
    server.write(shared(), &stamp(all, real));

    let mut shell = Shell::new().with_shared_space("Home").signed_in().start();
    shell.serve(&mut server);
    assert!(shell.space().tasks.contains_key(&created.id), "pulled");
    assert!(
        shell
            .toast()
            .is_some_and(|t| t.starts_with("This device's clock is 72 hours behind")),
        "{:?}",
        shell.toast()
    );
    let before = shell.space().tasks.len();
    let mine = shell.create_task("Mine");
    assert_eq!(shell.space().tasks.len(), before + 1, "{:?}", shell.toast());
    // Generation checkpoints aren't dropped either: a template's.
    let template = shell
        .commit(None, |d, c| {
            ops::convert_to_template(d, c, mine, "FREQ=DAILY").map(|c| (c.id, c.writes))
        })
        .expect("the conversion commits");
    assert!(shell.space().templates.contains_key(&template));
    shell.fire_timers_of(2_000);
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    assert!(server.data(shared()).templates.contains_key(&template));
}

/// A clock within the hour says nothing.
#[test]
fn a_clock_within_the_hour_is_not_mentioned() {
    let (mut shell, mut server) = setup();
    server.clock_offset_ms = 20 * 60_000;
    shell.serve(&mut server);
    assert!(shell.toast().is_none_or(|t| !t.contains("clock")));
}

// ───────── the token kept fresh for the event stream (review M2 #2) ─────────

const EVENTS_URL: &str = "https://iwilldo.svc.idanreed.com/api/v1/events";

fn listened_with(shell: &Shell, bearer: &str) -> bool {
    shell
        .platform_log
        .contains(&PlatformOperation::ListenEvents {
            url: EVENTS_URL.to_owned(),
            bearer: bearer.to_owned(),
        })
}

/// The token endpoint answers the next refresh with `access-<n>` /
/// `refresh-<n>`, and the server accepts that token.
fn next_tokens(server: &mut FakeServer, n: u32) {
    server.tokens.insert(format!("access-{n}"), me_id());
    server.refresh = Some(json_response(
        200,
        &serde_json::json!({
            "access_token": format!("access-{n}"),
            "refresh_token": format!("refresh-{n}"),
            "expires_in": 300,
        }),
    ));
}

/// A desktop signed in with a 5-minute token, synced, listening.
fn five_minute_session() -> (Shell, FakeServer) {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new().with_local_space("Personal");
    shell.stored_session = Some(session(shell.now_ms + 300_000));
    let mut shell = shell.start();
    shell.serve(&mut server);
    assert!(listened_with(&shell, "access-1"));
    (shell, server)
}

/// While the app is open the token is refreshed a minute before it
/// expires, with nothing else happening, and the event stream re-opened
/// with the fresh token: an edit made 10 minutes after the sign-in still
/// arrives live.
#[test]
fn the_token_is_refreshed_ahead_of_expiry_and_the_stream_follows() {
    let (mut shell, mut server) = five_minute_session();
    assert!(
        shell.timer_millis().contains(&240_000),
        "{:?}",
        shell.timer_millis()
    );
    for n in 2..=4 {
        next_tokens(&mut server, n);
        shell.now_ms += 240_000;
        shell.fire_timers_of(240_000);
        shell.serve(&mut server);
        assert!(listened_with(&shell, &format!("access-{n}")), "refresh {n}");
        assert_eq!(
            shell.stored_session.as_ref().unwrap().refresh_token,
            format!("refresh-{n}")
        );
        assert!(shell.timer_millis().contains(&240_000), "re-armed");
    }
    // 12 minutes on, a hint: the round needs no refresh.
    let posts = token_posts(&shell);
    shell.send(Event::App(AppEvent::ServerHint {
        space: personal().to_string(),
        seq: 1_000,
    }));
    shell.serve(&mut server);
    assert_eq!(token_posts(&shell), posts);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
}

/// The runtime reports a stream the server refused (its token expired, so
/// the server ended it and refused the reconnection): the core refreshes
/// and listens again.
#[test]
fn a_refused_stream_with_an_expired_token_is_refreshed_and_reopened() {
    let (mut shell, mut server) = five_minute_session();
    next_tokens(&mut server, 2);
    // The timer never fired (a laptop asleep): the token expired.
    shell.now_ms += 10 * 60_000;
    shell.send(Event::App(AppEvent::EventsRefused));
    shell.serve(&mut server);
    assert_eq!(token_posts(&shell), 1);
    assert!(listened_with(&shell, "access-2"));
}

/// A stream refused while its token is good is the server's doing (its
/// configuration): no refresh, so it can't loop; the timer still refreshes
/// ahead of expiry, which re-opens it.
#[test]
fn a_stream_refused_with_a_good_token_waits_for_the_timer() {
    let (mut shell, mut server) = five_minute_session();
    shell.now_ms += 10_000;
    shell.send(Event::App(AppEvent::EventsRefused));
    shell.serve(&mut server);
    assert_eq!(token_posts(&shell), 0);
    assert!(!shell.timer_millis().is_empty());
}

/// A phone refreshes for the stream only in the foreground.
#[test]
fn a_phone_in_the_background_doesnt_refresh_for_the_stream() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new()
        .with_kind(iwilldo_core::event::PlatformKind::Android)
        .with_local_space("Personal");
    shell.stored_session = Some(session(shell.now_ms + 300_000));
    let mut shell = shell.launch();
    shell.serve(&mut server);
    shell.send(Event::App(AppEvent::Background));
    next_tokens(&mut server, 2);
    shell.now_ms += 10 * 60_000;
    // The refresh timer (if a phone kept it running) and a stale stream's
    // refusal.
    shell.fire_timers_of(240_000);
    shell.send(Event::App(AppEvent::EventsRefused));
    shell.serve(&mut server);
    assert_eq!(token_posts(&shell), 0);
    // Back on the screen: refreshed, then listening with the new token.
    shell.send(Event::App(AppEvent::Foreground));
    shell.serve(&mut server);
    assert!(listened_with(&shell, "access-2"));
}

// ───────── one session shared by a profile's processes (review M2 #1) ─────────

/// The identity provider refuses this process's refresh token because
/// another process of the profile rotated it: the stored session (the other
/// process's) is adopted instead of signing out.
#[test]
fn a_refused_refresh_adopts_the_session_another_process_stored() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new().with_local_space("Personal");
    shell.stored_session = Some(session(shell.now_ms + 30_000));
    let mut shell = shell.start();
    // Meanwhile the other process refreshed: refresh-9 is the live one.
    let mut theirs = session(shell.now_ms + 300_000);
    theirs.access_token = "access-9".to_owned();
    theirs.refresh_token = "refresh-9".to_owned();
    shell.stored_session = Some(theirs.clone());
    server.tokens.insert("access-9".to_owned(), me_id());
    server.refresh = Some(json_response(
        400,
        &serde_json::json!({"error": "invalid_grant"}),
    ));
    shell.serve(&mut server);
    assert_eq!(token_posts(&shell), 1, "the adopted token was fresh");
    assert_eq!(shell.stored_session, Some(theirs), "theirs, untouched");
    assert!(!shell.auth_log.contains(&AuthOperation::SignOut));
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    assert!(listened_with(&shell, "access-9"));
}

/// The adopted session's access token has expired too: refresh again, with
/// the adopted refresh token.
#[test]
fn an_adopted_session_is_refreshed_with_its_own_refresh_token() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new().with_local_space("Personal");
    shell.stored_session = Some(session(shell.now_ms + 30_000));
    let mut shell = shell.start();
    let mut theirs = session(shell.now_ms - 1_000);
    theirs.refresh_token = "refresh-9".to_owned();
    shell.stored_session = Some(theirs);
    server.script = vec![json_response(
        400,
        &serde_json::json!({"error": "invalid_grant"}),
    )];
    next_tokens(&mut server, 10);
    shell.serve(&mut server);
    let bodies: Vec<String> = shell
        .http_log
        .iter()
        .filter(|r| r.url == TOKEN_ENDPOINT)
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .collect();
    assert_eq!(bodies.len(), 2);
    assert!(
        bodies[0].contains("refresh_token=refresh-1"),
        "{}",
        bodies[0]
    );
    assert!(
        bodies[1].contains("refresh_token=refresh-9"),
        "{}",
        bodies[1]
    );
    assert_eq!(
        shell.stored_session.as_ref().unwrap().refresh_token,
        "refresh-10"
    );
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
}

/// Another process already forgot the dead session: this one ends its own
/// without touching the store (it could hold a newer sign-in by then).
#[test]
fn a_refused_refresh_never_forgets_a_session_it_doesnt_hold() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new().with_local_space("Personal");
    shell.stored_session = Some(session(shell.now_ms + 30_000));
    let mut shell = shell.start();
    shell.stored_session = None;
    server.refresh = Some(json_response(
        400,
        &serde_json::json!({"error": "invalid_grant"}),
    ));
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::SignedOut);
    assert!(!shell.auth_log.contains(&AuthOperation::SignOut));

    // Someone signs in again in another process; this one picks the new
    // session up when it comes to the foreground.
    let mut again = session(shell.now_ms + 3_600_000);
    again.refresh_token = "refresh-new".to_owned();
    shell.stored_session = Some(again);
    shell.send(Event::App(AppEvent::Foreground));
    shell.serve(&mut server);
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Idle);
    assert!(shell.store.outbox.is_empty());
}
