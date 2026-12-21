//! Proptest strategies for replication types, shared by the property tests.
//!
//! Changes draw from small pools of ids (each with one kind), values and
//! stamps, so they collide on registers often, including equal stamps with
//! different values (broken by value, ADR 0002).
#![allow(dead_code)]

use iwilldo_domain::{
    Assignee, ChecklistField, ChecklistParent, Creator, DayPlacement, Field, FolderField, Home, Id,
    Kind, LocalDate, Nature, ProjectField, SectionField, TaskField, TaskState, TemplateField,
    TemplateLink,
};
use iwilldo_sync::{Change, Hlc, SpaceReplica};
use proptest::prelude::*;

pub const KINDS: [Kind; 6] = [
    Kind::Folder,
    Kind::Project,
    Kind::Section,
    Kind::Task,
    Kind::Checklist,
    Kind::Template,
];

/// Ids per kind in the pool.
pub const PER_KIND: u128 = 2;

pub fn id(n: u128) -> Id {
    format!("{n:032x}").parse().unwrap()
}

pub fn space() -> Id {
    id(0x5ace)
}

/// The pool id `n` of `kind` (ids never change kind).
pub fn pool_id(kind: Kind, n: u128) -> Id {
    let k = KINDS.iter().position(|k| *k == kind).unwrap() as u128;
    id(0x100 + k * 0x10 + n)
}

pub fn hlc() -> impl Strategy<Value = Hlc> {
    (1i64..30, 0u32..3, 1u64..5).prop_map(|(wall_ms, counter, node)| Hlc {
        wall_ms,
        counter,
        node,
    })
}

pub fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        "[a-c]{1,3}",
        Just("ünïcødé ✓".to_owned()),
    ]
}

/// A valid order key: base-62, non-empty, not ending in `'0'`.
pub fn order_key() -> impl Strategy<Value = String> {
    "[0-9A-Za-z]{0,3}[1-9A-Za-z]"
}

pub fn date() -> impl Strategy<Value = LocalDate> {
    (0i32..6).prop_map(|d| LocalDate::from_ymd(2026, 12, 20).unwrap().add_days(d))
}

pub fn timestamp() -> impl Strategy<Value = i64> {
    1_700_000_000_000i64..1_700_000_000_100
}

pub fn ref_id() -> impl Strategy<Value = Id> {
    (0u128..4).prop_map(|n| id(0x900 + n))
}

pub fn opt_ref_id() -> impl Strategy<Value = Option<Id>> {
    proptest::option::of(ref_id())
}

pub fn creator() -> impl Strategy<Value = Creator> {
    (opt_ref_id(), opt_ref_id()).prop_map(|(user, agent)| Creator { user, agent })
}

pub fn nature() -> impl Strategy<Value = Nature> {
    prop_oneof![
        Just(Nature::Red),
        Just(Nature::Green),
        Just(Nature::Unknown)
    ]
}

pub fn assignee() -> impl Strategy<Value = Assignee> {
    prop_oneof![
        Just(Assignee::Unset),
        Just(Assignee::Anyone),
        ref_id().prop_map(Assignee::User)
    ]
}

pub fn home() -> impl Strategy<Value = Home> {
    (ref_id(), order_key()).prop_map(|(section, key)| Home { section, key })
}

pub fn day() -> impl Strategy<Value = Option<DayPlacement>> {
    proptest::option::of((date(), order_key()).prop_map(|(date, key)| DayPlacement { date, key }))
}

pub fn color() -> impl Strategy<Value = Option<String>> {
    proptest::option::of(prop_oneof![
        Just("red".to_owned()),
        Just("teal".to_owned()),
        "#[0-9a-f]{6}"
    ])
}

/// Any field of `kind` except its `deleted` tombstone.
pub fn live_field(kind: Kind) -> BoxedStrategy<Field> {
    match kind {
        Kind::Folder => prop_oneof![
            text().prop_map(FolderField::Title),
            opt_ref_id().prop_map(FolderField::Parent),
            order_key().prop_map(FolderField::Key),
            timestamp().prop_map(FolderField::CreatedAt),
        ]
        .prop_map(Field::Folder)
        .boxed(),
        Kind::Project => prop_oneof![
            text().prop_map(ProjectField::Title),
            text().prop_map(ProjectField::Icon),
            color().prop_map(ProjectField::Color),
            any::<bool>().prop_map(ProjectField::Inbox),
            opt_ref_id().prop_map(ProjectField::Parent),
            opt_ref_id().prop_map(ProjectField::DefaultAssignee),
            order_key().prop_map(ProjectField::Key),
            timestamp().prop_map(ProjectField::CreatedAt),
            creator().prop_map(ProjectField::CreatedBy),
        ]
        .prop_map(Field::Project)
        .boxed(),
        Kind::Section => prop_oneof![
            ref_id().prop_map(SectionField::Project),
            text().prop_map(SectionField::Title),
            order_key().prop_map(SectionField::Key),
            timestamp().prop_map(SectionField::CreatedAt),
            creator().prop_map(SectionField::CreatedBy),
        ]
        .prop_map(Field::Section)
        .boxed(),
        Kind::Task => prop_oneof![
            text().prop_map(TaskField::Title),
            text().prop_map(TaskField::Description),
            prop_oneof![Just(TaskState::Todo), Just(TaskState::Done)].prop_map(TaskField::State),
            nature().prop_map(TaskField::Nature),
            home().prop_map(TaskField::Home),
            day().prop_map(TaskField::Day),
            proptest::option::of(order_key()).prop_map(TaskField::Stash),
            assignee().prop_map(TaskField::Assignee),
            timestamp().prop_map(TaskField::ToggledAt),
            proptest::option::of(
                (ref_id(), date()).prop_map(|(template, date)| TemplateLink { template, date })
            )
            .prop_map(TaskField::Template),
            timestamp().prop_map(TaskField::CreatedAt),
            creator().prop_map(TaskField::CreatedBy),
            proptest::option::of(timestamp()).prop_map(TaskField::TrashedAt),
        ]
        .prop_map(Field::Task)
        .boxed(),
        Kind::Checklist => prop_oneof![
            prop_oneof![
                ref_id().prop_map(ChecklistParent::Task),
                ref_id().prop_map(ChecklistParent::Template)
            ]
            .prop_map(ChecklistField::Parent),
            text().prop_map(ChecklistField::Text),
            any::<bool>().prop_map(ChecklistField::Done),
            proptest::option::of(timestamp()).prop_map(ChecklistField::CheckedAt),
            order_key().prop_map(ChecklistField::Key),
            timestamp().prop_map(ChecklistField::CreatedAt),
            creator().prop_map(ChecklistField::CreatedBy),
        ]
        .prop_map(Field::Checklist)
        .boxed(),
        Kind::Template => prop_oneof![
            text().prop_map(TemplateField::Title),
            text().prop_map(TemplateField::Description),
            prop_oneof![
                Just("FREQ=DAILY;INTERVAL=1".to_owned()),
                Just("FREQ=WEEKLY;BYDAY=MO".to_owned())
            ]
            .prop_map(TemplateField::Rule),
            date().prop_map(TemplateField::Start),
            home().prop_map(TemplateField::Home),
            nature().prop_map(TemplateField::Nature),
            assignee().prop_map(TemplateField::Assignee),
            date().prop_map(TemplateField::Checkpoint),
            timestamp().prop_map(TemplateField::CreatedAt),
            creator().prop_map(TemplateField::CreatedBy),
        ]
        .prop_map(Field::Template)
        .boxed(),
    }
}

pub fn deleted(kind: Kind, value: bool) -> Field {
    match kind {
        Kind::Folder => Field::Folder(FolderField::Deleted(value)),
        Kind::Project => Field::Project(ProjectField::Deleted(value)),
        Kind::Section => Field::Section(SectionField::Deleted(value)),
        Kind::Task => Field::Task(TaskField::Deleted(value)),
        Kind::Checklist => Field::Checklist(ChecklistField::Deleted(value)),
        Kind::Template => Field::Template(TemplateField::Deleted(value)),
    }
}

/// Any field of `kind`, tombstones (rarely) included.
pub fn field_of(kind: Kind) -> BoxedStrategy<Field> {
    prop_oneof![
        12 => live_field(kind),
        1 => any::<bool>().prop_map(move |v| deleted(kind, v)),
    ]
    .boxed()
}

pub fn kind() -> impl Strategy<Value = Kind> {
    proptest::sample::select(KINDS.to_vec())
}

pub fn change() -> impl Strategy<Value = Change> {
    (kind(), 0..PER_KIND)
        .prop_flat_map(|(kind, n)| (Just(pool_id(kind, n)), field_of(kind), hlc()))
        .prop_map(|(id, field, hlc)| Change { id, field, hlc })
}

pub fn changes(max: usize) -> impl Strategy<Value = Vec<Change>> {
    proptest::collection::vec(change(), 0..max)
}

pub fn state_of<'a>(changes: impl IntoIterator<Item = &'a Change>) -> SpaceReplica {
    let mut s = SpaceReplica::new(space());
    s.apply_all(changes);
    s
}

/// State-based merge: everything `b` knows, applied to `a`.
pub fn merge(a: &SpaceReplica, b: &SpaceReplica) -> SpaceReplica {
    let mut out = a.clone();
    out.apply_all(&b.to_changes());
    out
}

/// A deterministic shuffle (an LCG seeded by `seed`).
pub fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut rng = seed;
    for k in (1..items.len()).rev() {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        items.swap(k, (rng >> 33) as usize % (k + 1));
    }
}
