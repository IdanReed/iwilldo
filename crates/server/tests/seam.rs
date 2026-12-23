//! The seam MCP and REST build on (`read_space`, `write_space`, `now`,
//! `spaces_of`) and the server's own writes: stamping, all or nothing,
//! recurring generation, the trash purge.

mod common;

use std::time::Duration;

use common::{Device, add_task, env, write};
use iwilldo_domain::ops::{self, NewTask};
use iwilldo_domain::search::SearchIndex;
use iwilldo_domain::{
    Assignee, Creator, Field, Id, LocalDate, TaskField, TaskState, TemplateField, ids,
};
use iwilldo_server::Caller;
use iwilldo_store::{ImportData, ServerStore};
use iwilldo_sync::{Change, Hlc};

const DAY: Duration = Duration::from_secs(24 * 3600);

#[tokio::test]
async fn writes_are_stamped_by_the_server_and_reach_devices() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let mut phone = Device::new(&alice, 1);
    let local = phone.add_task(home.id, "From the phone");
    phone.sync(&env).await;

    let task = add_task(&env, &alice.caller(), home.id, "From MCP").await;
    let data = iwilldo_server::read_space(env.state(), &alice.caller(), home.id)
        .await
        .unwrap();
    assert_eq!(data.name, "Home");
    assert_eq!(data.members.len(), 1);
    assert_eq!(data.profiles.len(), 1);
    assert_eq!(data.tasks[&task].title, "From MCP");
    assert_eq!(
        data.tasks[&task].created_by,
        Creator {
            user: Some(alice.id),
            agent: None
        }
    );
    let title = env
        .server_register(
            home.id,
            task,
            Field::Task(TaskField::Title(String::new())).key(),
        )
        .unwrap();
    assert_eq!(title.hlc.node, env.state().node());
    assert!(title.hlc.wall_ms >= env.clock.now_ms());

    // A server edit wins over what it read, even a device stamp from a
    // clock running ahead (within the day the server allows).
    let ahead = env.clock.now_ms() + 3_600_000;
    phone.edit_at(home.id, ahead, |data, ctx| {
        ops::update_tasks(
            data,
            ctx,
            &[(
                local,
                ops::TaskPatch {
                    title: Some("Phone, an hour ahead".into()),
                    ..Default::default()
                },
            )],
        )
    });
    phone.sync(&env).await;
    write(&env, &alice.caller(), home.id, move |data, ctx| {
        ops::toggle_done(data, ctx, &[local])
    })
    .await
    .unwrap();
    let rename = env
        .server_register(
            home.id,
            local,
            Field::Task(TaskField::Title(String::new())).key(),
        )
        .unwrap();
    let done = env
        .server_register(
            home.id,
            local,
            Field::Task(TaskField::State(TaskState::Todo)).key(),
        )
        .unwrap();
    assert!(done.hlc > rename.hlc, "{:?} vs {:?}", done.hlc, rename.hlc);

    phone.sync(&env).await;
    let on_phone = phone.data(home.id);
    assert_eq!(on_phone.tasks[&task].title, "From MCP");
    assert_eq!(on_phone.tasks[&local].state, TaskState::Done);
}

#[tokio::test]
async fn agents_are_recorded_as_creators() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let agent = env
        .state()
        .store()
        .create_agent(alice.id, "Claude", [7; 32], 0)
        .unwrap();
    let caller = Caller::Agent {
        agent: agent.id,
        user: alice.id,
    };
    let task = add_task(&env, &caller, home.id, "Via Claude").await;
    let data = iwilldo_server::read_space(env.state(), &caller, home.id)
        .await
        .unwrap();
    assert_eq!(
        data.tasks[&task].created_by,
        Creator {
            user: Some(alice.id),
            agent: Some(agent.id)
        }
    );
    assert_eq!(data.agents.len(), 1);
    // The caller's spaces with their names and members (F2: `SpaceInfo`).
    let spaces = iwilldo_server::spaces_of(env.state(), &caller)
        .await
        .unwrap();
    assert_eq!(
        spaces.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![home.id]
    );
    assert_eq!(spaces[0].name, "Home");
    assert_eq!(spaces[0].members, data.members);
}

#[tokio::test]
async fn a_failed_or_invalid_operation_writes_nothing() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let before = env.state().store().log_since(home.id, 0).unwrap();

    // A domain error: its kind becomes the status, its message the text.
    let missing = Id::v7(1, [1; 10]);
    let err = write(&env, &alice.caller(), home.id, move |data, ctx| {
        let created = ops::create_task(
            data,
            ctx,
            NewTask {
                title: "partial".into(),
                ..NewTask::default()
            },
        )?;
        let mut writes = created.writes;
        writes.extend(ops::toggle_done(data, ctx, &[missing])?);
        Ok(writes)
    })
    .await
    .unwrap_err();
    assert_eq!(err.status, 404);
    assert_eq!(err.message, format!("task {missing} not found"));
    let err = write(&env, &alice.caller(), home.id, |data, ctx| {
        Ok(ops::create_task(data, ctx, NewTask::default())?.writes)
    })
    .await
    .unwrap_err();
    assert_eq!(err.status, 400);

    // Texts over the sync bounds: the operation refuses them itself (review
    // M1 #5), 400 with a readable message, nothing applied ...
    let err = write(&env, &alice.caller(), home.id, |data, ctx| {
        Ok(ops::create_task(
            data,
            ctx,
            NewTask {
                title: "x".repeat(2000),
                ..NewTask::default()
            },
        )?
        .writes)
    })
    .await
    .unwrap_err();
    assert_eq!((err.status, err.code.as_str()), (400, "bad_request"));
    assert_eq!(err.message, "Title is too long (max 1024 bytes)");
    assert_eq!(env.state().store().log_since(home.id, 0).unwrap(), before);
    // ... and a write that bypasses the operations still meets the store's
    // bounds: 400 invalid_change, nothing applied.
    let err = write(&env, &alice.caller(), home.id, |data, ctx| {
        let mut writes = ops::create_task(
            data,
            ctx,
            NewTask {
                title: "ok".into(),
                ..NewTask::default()
            },
        )?
        .writes;
        let id = writes[0].id;
        writes.push(iwilldo_domain::Write {
            id,
            field: iwilldo_domain::Field::Task(iwilldo_domain::TaskField::Title(
                "two\nlines".into(),
            )),
        });
        Ok(writes)
    })
    .await
    .unwrap_err();
    assert_eq!((err.status, err.code.as_str()), (400, "invalid_change"));
    assert_eq!(env.state().store().log_since(home.id, 0).unwrap(), before);

    // An operation that changes nothing writes nothing (and still answers).
    let answer = iwilldo_server::write_space(env.state(), &alice.caller(), home.id, |_, _| {
        Ok((42, vec![]))
    })
    .await
    .unwrap();
    assert_eq!(answer, 42);
    assert_eq!(env.state().store().log_since(home.id, 0).unwrap(), before);
}

#[tokio::test]
async fn now_is_the_server_clock_in_iwilldo_tz() {
    let env = env().await;
    let (ms, today) = iwilldo_server::now(env.state());
    assert_eq!(ms, env.clock.now_ms());
    assert_eq!(today, LocalDate::from_utc_ms(ms).unwrap(), "UTC by default");
}

/// Upkeep before a read: the inbox comes back after a dataset reset; due
/// recurring instances appear, stamped `Hlc::generated`, at most once a
/// minute per space.
#[tokio::test]
async fn reads_generate_due_instances_once_a_minute() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let task = add_task(&env, &alice.caller(), home.id, "Water the plants").await;
    let template =
        iwilldo_server::write_space(env.state(), &alice.caller(), home.id, move |data, ctx| {
            let created = ops::convert_to_template(data, ctx, task, "FREQ=DAILY")?;
            Ok((created.id, created.writes))
        })
        .await
        .unwrap();
    let (_, today) = iwilldo_server::now(env.state());
    let instance = |date: LocalDate| ids::instance_id(home.id, template, date);

    // The template's writes came after this minute's upkeep: none yet.
    let data = iwilldo_server::read_space(env.state(), &alice.caller(), home.id)
        .await
        .unwrap();
    assert!(!data.tasks.contains_key(&instance(today)));

    env.clock.advance(Duration::from_secs(61));
    let mut hints = env.state().subscribe();
    let data = iwilldo_server::read_space(env.state(), &alice.caller(), home.id)
        .await
        .unwrap();
    let generated = &data.tasks[&instance(today)];
    assert_eq!(generated.title, "Water the plants");
    assert_eq!(generated.template.unwrap().template, template);
    let stamp = env
        .server_register(
            home.id,
            instance(today),
            Field::Task(TaskField::Title(String::new())).key(),
        )
        .unwrap()
        .hlc;
    assert_eq!(stamp, Hlc::generated(today));
    let checkpoint = env
        .server_register(
            home.id,
            template,
            Field::Template(TemplateField::Checkpoint(today)).key(),
        )
        .unwrap();
    assert_eq!(checkpoint.hlc.node, env.state().node());
    assert_eq!(hints.try_recv().unwrap().space, home.id);

    // The next day's occurrence, once that day has started.
    let tomorrow = today.add_days(1);
    env.clock.set(tomorrow.utc_midnight_ms() + 1000);
    let data = iwilldo_server::read_space(env.state(), &alice.caller(), home.id)
        .await
        .unwrap();
    assert!(data.tasks.contains_key(&instance(tomorrow)));
    // Trashed instances are never regenerated.
    write(&env, &alice.caller(), home.id, move |data, ctx| {
        let instance = ids::instance_id(data.id, template, tomorrow);
        ops::trash(data, ctx, &[instance])
    })
    .await
    .unwrap();
    env.clock.advance(Duration::from_secs(120));
    let data = iwilldo_server::read_space(env.state(), &alice.caller(), home.id)
        .await
        .unwrap();
    assert!(data.tasks[&instance(tomorrow)].trashed_at.is_some());
}

/// The upkeep before a write commits on its own; when the write itself then
/// fails, listeners still hear about the upkeep's writes (review M2 #7).
#[tokio::test]
async fn upkeep_committed_by_a_failing_write_is_announced() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let task = add_task(&env, &alice.caller(), home.id, "Water the plants").await;
    let template =
        iwilldo_server::write_space(env.state(), &alice.caller(), home.id, move |data, ctx| {
            let created = ops::convert_to_template(data, ctx, task, "FREQ=DAILY")?;
            Ok((created.id, created.writes))
        })
        .await
        .unwrap();
    let (_, today) = iwilldo_server::now(env.state());
    env.clock.advance(Duration::from_secs(61));
    let before = env.state().store().log_since(home.id, 0).unwrap().0;
    let mut hints = env.state().subscribe();

    // A domain error after the upkeep generated today's instance.
    let missing = Id::v7(1, [1; 10]);
    let err =
        iwilldo_server::write_space(env.state(), &alice.caller(), home.id, move |data, ctx| {
            Ok(((), ops::toggle_done(data, ctx, &[missing])?))
        })
        .await
        .unwrap_err();
    assert_eq!(err.status, 404);
    let after = env.state().store().log_since(home.id, 0).unwrap().0;
    assert!(after > before, "the upkeep wrote");
    assert!(
        env.server_data(home.id)
            .tasks
            .contains_key(&ids::instance_id(home.id, template, today))
    );
    let hint = hints.try_recv().expect("a hint for the upkeep's writes");
    assert_eq!((hint.space, hint.seq), (home.id, after));

    // A write the bounds refuse (400) on the next day: the same.
    env.clock.set(today.add_days(1).utc_midnight_ms() + 1000);
    let err = iwilldo_server::write_space(env.state(), &alice.caller(), home.id, move |_, _| {
        Ok((
            (),
            vec![iwilldo_domain::Write {
                id: task,
                field: Field::Task(TaskField::Title("x".repeat(2000))),
            }],
        ))
    })
    .await
    .unwrap_err();
    assert_eq!(err.status, 400);
    let generated = env.state().store().log_since(home.id, 0).unwrap().0;
    assert!(generated > after, "tomorrow's instance was generated");
    let hint = hints.try_recv().expect("a hint for the upkeep's writes");
    assert_eq!((hint.space, hint.seq), (home.id, generated));
}

#[tokio::test]
async fn generation_fills_the_projects_default_assignee() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let inbox = ids::inbox_project_id(home.id);
    let user = alice.id;
    let task = add_task(&env, &alice.caller(), home.id, "Bins").await;
    write(&env, &alice.caller(), home.id, move |data, ctx| {
        let mut writes = ops::update_project(
            data,
            ctx,
            inbox,
            ops::ProjectPatch {
                default_assignee: Some(Some(user)),
                ..Default::default()
            },
        )?;
        let after = data.applied(&writes);
        writes.extend(ops::convert_to_template(&after, ctx, task, "FREQ=WEEKLY")?.writes);
        Ok(writes)
    })
    .await
    .unwrap();
    env.clock.advance(Duration::from_secs(61));
    let data = iwilldo_server::read_space(env.state(), &alice.caller(), home.id)
        .await
        .unwrap();
    let instance = data.tasks.values().find(|t| t.template.is_some()).unwrap();
    assert_eq!(instance.assignee, Assignee::User(alice.id));
}

#[tokio::test]
async fn reads_restore_a_missing_inbox() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    env.state().store().reset_dataset().unwrap();
    assert!(env.server_data(home.id).projects.is_empty());
    let data = iwilldo_server::read_space(env.state(), &alice.caller(), home.id)
        .await
        .unwrap();
    assert!(data.projects[&ids::inbox_project_id(home.id)].inbox);
    assert!(
        env.server_data(home.id)
            .sections
            .contains_key(&ids::inbox_section_id(home.id))
    );
}

/// The 15-minute job tombstones tasks trashed more than 30 days ago in every
/// space the server has seen, and devices receive the tombstones.
#[tokio::test]
async fn the_purge_job_tombstones_expired_trash() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let old = add_task(&env, &alice.caller(), home.id, "Old").await;
    let recent = add_task(&env, &alice.caller(), home.id, "Recent").await;
    write(&env, &alice.caller(), home.id, move |data, ctx| {
        ops::trash(data, ctx, &[old])
    })
    .await
    .unwrap();
    let mut phone = Device::new(&alice, 1);
    phone.sync(&env).await;
    assert!(phone.data(home.id).tasks[&old].trashed_at.is_some());

    env.clock.advance(20 * DAY);
    write(&env, &alice.caller(), home.id, move |data, ctx| {
        ops::trash(data, ctx, &[recent])
    })
    .await
    .unwrap();
    // Exactly 30 days is kept (strict), a millisecond more is not.
    env.clock.advance(10 * DAY);
    assert_eq!(iwilldo_server::jobs::purge_trash(env.state()).await, 0);
    env.clock.advance(Duration::from_millis(1));
    let mut hints = env.state().subscribe();
    assert_eq!(iwilldo_server::jobs::purge_trash(env.state()).await, 1);
    assert_eq!(hints.try_recv().unwrap().space, home.id);
    let data = env.server_data(home.id);
    assert!(!data.tasks.contains_key(&old));
    assert!(data.tombstones.contains(&old));
    assert!(data.tasks[&recent].trashed_at.is_some());
    assert_eq!(iwilldo_server::jobs::purge_trash(env.state()).await, 0);

    phone.sync(&env).await;
    assert!(!phone.data(home.id).tasks.contains_key(&old));
}

/// The purge covers every space the server holds, also one nothing has
/// touched since the server started (F2: it used to purge only the spaces
/// seen since start, so an imported space idle after a restart kept its
/// expired trash).
#[tokio::test]
async fn the_purge_job_covers_spaces_untouched_since_start() {
    let env = env().await;
    let alice = env.user("alice").await;
    // A space written straight into the store, as an import (or a server
    // that restarted) leaves it: nothing in this process has seen it.
    let (space, old) = {
        let mut store = env.state().store();
        let space = store.create_space(alice.id, "Imported").unwrap().id;
        let mut data = iwilldo_domain::SpaceData::new(space);
        let mut writes = ops::ensure_inbox(&data, env.clock.now_ms());
        data.apply(&writes);
        let old = Id::v7(1, [7; 10]);
        let mut ids = std::iter::once(old);
        struct Once<'a>(&'a mut std::iter::Once<Id>);
        impl iwilldo_domain::IdSource for Once<'_> {
            fn next_id(&mut self) -> Id {
                self.0.next().expect("one id")
            }
        }
        let mut source = Once(&mut ids);
        let mut ctx = ops::Ctx {
            now_ms: env.clock.now_ms(),
            today: iwilldo_server::now(env.state()).1,
            actor: Creator::default(),
            ids: &mut source,
        };
        let created = ops::create_task(
            &data,
            &mut ctx,
            NewTask {
                title: "Old".into(),
                ..NewTask::default()
            },
        )
        .unwrap();
        data.apply(&created.writes);
        writes.extend(created.writes);
        writes.extend(ops::trash(&data, &mut ctx, &[old]).unwrap());
        let hlc = Hlc {
            wall_ms: env.clock.now_ms(),
            counter: 0,
            node: 5,
        };
        let changes: Vec<iwilldo_sync::Change> = writes
            .into_iter()
            .map(|w| iwilldo_sync::Change::stamp(w, hlc))
            .collect();
        store.apply_server_changes(space, &changes).unwrap();
        (space, old)
    };
    env.clock.advance(31 * DAY);
    assert_eq!(iwilldo_server::jobs::purge_trash(env.state()).await, 1);
    assert!(env.server_data(space).tombstones.contains(&old));
}

/// The job runs on its own every `IWILLDO_PURGE_INTERVAL_SECS`.
#[tokio::test]
async fn the_purge_job_runs_on_its_interval() {
    let env = common::env_with(iwilldo_dev_oidc::Alg::RS256, |c| {
        c.purge_interval = Duration::from_millis(200);
    })
    .await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let old = add_task(&env, &alice.caller(), home.id, "Old").await;
    write(&env, &alice.caller(), home.id, move |data, ctx| {
        ops::trash(data, ctx, &[old])
    })
    .await
    .unwrap();
    let mut hints = env.state().subscribe();
    env.clock.advance(31 * DAY);
    let hint = tokio::time::timeout(Duration::from_secs(5), hints.recv())
        .await
        .expect("the job ran")
        .unwrap();
    assert_eq!(hint.space, home.id);
    assert!(env.server_data(home.id).tombstones.contains(&old));
}

/// A space in memory is no way in: membership is asked of the store on every
/// use, for a removed member and a deleted space too.
#[tokio::test]
async fn a_space_in_memory_is_shut_to_everyone_but_its_members() {
    let env = env().await;
    let alice = env.user("alice").await;
    let mallory = env.user("mallory").await;
    let home = env.create_space(&alice, "Home").await;
    let bob = env.share(&alice, home.id, "bob").await;
    add_task(&env, &alice.caller(), home.id, "Private").await;
    let read = async |caller: Caller| {
        iwilldo_server::read_space(env.state(), &caller, home.id)
            .await
            .map(|data| data.search_index().search(&data, "private", 10).len())
            .map_err(|e| e.status)
    };

    // In memory from here on, with its search index.
    assert_eq!(read(alice.caller()).await, Ok(1));
    assert_eq!(read(mallory.caller()).await, Err(403));
    assert_eq!(read(bob.caller()).await, Ok(1));

    let member = format!("/api/v1/spaces/{}/members/{}", home.id, bob.id);
    let (status, body) = env.delete(&alice.token, &member).await;
    assert!(status.is_success(), "{body}");
    assert_eq!(read(bob.caller()).await, Err(403));
    assert_eq!(read(alice.caller()).await, Ok(1));

    // A refused read leaves the space usable, and a deleted one is gone.
    let space = format!("/api/v1/spaces/{}", home.id);
    let (status, body) = env.delete(&alice.token, &space).await;
    assert!(status.is_success(), "{body}");
    assert_eq!(read(alice.caller()).await, Err(403));
    assert_eq!(read(bob.caller()).await, Err(403));
}

/// Reads come from memory, brought up to date from the log: whoever wrote
/// (a device, the server, its upkeep, another process), they hold exactly
/// what the store does, and so does their search index.
#[tokio::test]
async fn reads_from_memory_match_the_store() {
    let env = env().await;
    let alice = env.user("alice").await;
    let home = env.create_space(&alice, "Home").await;
    let check = async |what: &str, title: &str| {
        let data = iwilldo_server::read_space(env.state(), &alice.caller(), home.id)
            .await
            .unwrap();
        let stored = env.server_data(home.id);
        assert_eq!(data.tasks, stored.tasks, "{what}");
        assert_eq!(data.templates, stored.templates, "{what}");
        assert_eq!(data.projects, stored.projects, "{what}");
        assert_eq!(data.sections, stored.sections, "{what}");
        assert_eq!(data.checklist, stored.checklist, "{what}");
        assert_eq!(data.tombstones, stored.tombstones, "{what}");
        assert_eq!(*data.search_index(), SearchIndex::build(&stored), "{what}");
        let hits = data.search_index().search(&data, title, 10);
        assert_eq!(
            !hits.is_empty(),
            !title.is_empty(),
            "{what}: finds {title:?}"
        );
        data
    };

    let mut phone = Device::new(&alice, 1);
    let first = phone.add_task(home.id, "Alpha");
    phone.sync(&env).await;
    let before = check("a device's push", "alpha").await;

    let second = add_task(&env, &alice.caller(), home.id, "Bravo").await;
    check("a server write", "bravo").await;
    // A read keeps what it saw.
    assert!(!before.tasks.contains_key(&second));
    assert!(
        before
            .search_index()
            .search(&before, "bravo", 10)
            .is_empty()
    );

    write(&env, &alice.caller(), home.id, move |data, ctx| {
        ops::trash(data, ctx, &[first])
    })
    .await
    .unwrap();
    let data = check("a trashed task", "bravo").await;
    assert!(data.search_index().search(&data, "alpha", 10).is_empty());

    write(&env, &alice.caller(), home.id, move |data, ctx| {
        let created = ops::convert_to_template(data, ctx, second, "FREQ=DAILY")?;
        Ok(created.writes)
    })
    .await
    .unwrap();
    // The upkeep generates an instance, then (a month on) purges the trash.
    env.clock.advance(Duration::from_secs(61));
    check("generated instances", "bravo").await;
    env.clock.advance(31 * DAY);
    let data = check("the purge", "bravo").await;
    assert!(!data.tasks.contains_key(&first) && data.knows(first));

    let mut other =
        ServerStore::open(&env.data_dir().join(iwilldo_server::config::DB_FILE)).unwrap();
    let third = add_task(&env, &alice.caller(), home.id, "Delta").await;
    check("another server write", "delta").await;
    let change = Change {
        id: third,
        field: Field::Task(TaskField::Title("Charlie".into())),
        hlc: Hlc {
            wall_ms: env.clock.now_ms() + 1000,
            counter: 0,
            node: 9,
        },
    };
    other.apply_server_changes(home.id, &[change]).unwrap();
    check("another process", "charlie").await;

    // A replaced dataset with the same space starts over.
    let users = vec![other.user(alice.id).unwrap().unwrap()];
    let info = other.spaces_of(alice.id).unwrap().remove(0);
    other
        .import_dataset(&ImportData {
            users,
            spaces: vec![(info, Vec::new())],
            agents: Vec::new(),
        })
        .unwrap();
    let data = check("a new dataset", "").await;
    assert!(data.tasks.is_empty());
}
