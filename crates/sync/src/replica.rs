//! One space's registers (ADR 0002 §Registers).

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Bound;

use iwilldo_domain::{Field, FieldKey, Id, Kind, SpaceData, SpaceId, Write};

use crate::{Change, Hlc};

/// A register's current value and stamp.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Register {
    pub field: Field,
    pub hlc: Hlc,
}

/// What applying one change did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    /// The register took the change's value.
    Won,
    /// The register already held a winning value (or this exact one).
    Lost,
    /// The change's kind differs from the id's kind, or the id is
    /// tombstoned and the change isn't its tombstone: ignored.
    Rejected,
}

/// The canonical JSON of a register value: equal stamps are broken by it.
/// `serde_json` writes struct fields in declaration order and has no
/// whitespace, so every replica (and every build) gets the same bytes.
pub fn canonical_value(field: &Field) -> String {
    serde_json::to_string(field).expect("register values always serialise")
}

/// The merge rule: does `new` replace `old` in a register?
/// - `Deleted` registers: `true` wins whatever the stamps (a tombstone is
///   final); between equal booleans, the newer stamp.
/// - Otherwise the newer HLC wins; on equal HLCs the larger value, compared
///   by its canonical JSON, wins.
///
/// Commutative and idempotent: every replica ends at the same value.
pub fn wins(new: &Register, old: &Register) -> bool {
    if let (Some(n), Some(o)) = (new.field.deleted_value(), old.field.deleted_value())
        && n != o
    {
        return n;
    }
    match new.hlc.cmp(&old.hlc) {
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => canonical_value(&new.field) > canonical_value(&old.field),
    }
}

/// The `deleted` register of an entity of `kind`.
pub fn deleted_key(kind: Kind) -> FieldKey {
    FieldKey {
        kind,
        name: "deleted",
    }
}

/// The smallest key in `(Id, FieldKey)` order for `id`, for range scans.
fn first_key(id: Id) -> (Id, FieldKey) {
    (
        id,
        FieldKey {
            kind: Kind::Folder,
            name: "",
        },
    )
}

/// All registers of one space.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpaceReplica {
    pub space: SpaceId,
    registers: BTreeMap<(Id, FieldKey), Register>,
    kinds: BTreeMap<Id, Kind>,
}

impl SpaceReplica {
    pub fn new(space: SpaceId) -> SpaceReplica {
        SpaceReplica {
            space,
            registers: BTreeMap::new(),
            kinds: BTreeMap::new(),
        }
    }

    /// Merges one change ([`wins`]); a change that loses leaves the replica
    /// untouched.
    ///
    /// Once an id's `Deleted(true)` wins, every other register of that id is
    /// dropped and later changes to them are [`Applied::Rejected`], so a
    /// tombstone ends in the same state whether edits arrive before or after
    /// it. The id keeps its kind.
    pub fn apply(&mut self, change: &Change) -> Applied {
        let kind = change.field.kind();
        if self.kinds.get(&change.id).is_some_and(|k| *k != kind) {
            return Applied::Rejected;
        }
        let tombstone = change.field.deleted_value() == Some(true);
        if self.is_tombstoned(change.id) && !tombstone {
            return Applied::Rejected;
        }
        let key = change.key();
        let new = Register {
            field: change.field.clone(),
            hlc: change.hlc,
        };
        if let Some(old) = self.registers.get(&key)
            && !wins(&new, old)
        {
            return Applied::Lost;
        }
        self.registers.insert(key, new);
        self.kinds.insert(change.id, kind);
        if tombstone {
            self.drop_all_but_tombstone(change.id, kind);
        }
        Applied::Won
    }

    fn drop_all_but_tombstone(&mut self, id: Id, kind: Kind) {
        let deleted = deleted_key(kind);
        let doomed: Vec<(Id, FieldKey)> = self
            .registers
            .range((Bound::Included(first_key(id)), Bound::Unbounded))
            .take_while(|((i, _), _)| *i == id)
            .map(|(k, _)| *k)
            .filter(|(_, f)| *f != deleted)
            .collect();
        for k in doomed {
            self.registers.remove(&k);
        }
    }

    /// Merges changes in order; returns those that won.
    pub fn apply_all<'a>(&mut self, changes: impl IntoIterator<Item = &'a Change>) -> Vec<Change> {
        changes
            .into_iter()
            .filter(|c| self.apply(c) == Applied::Won)
            .cloned()
            .collect()
    }

    pub fn get(&self, id: Id, key: FieldKey) -> Option<&Register> {
        self.registers.get(&(id, key))
    }

    pub fn kind_of(&self, id: Id) -> Option<Kind> {
        self.kinds.get(&id).copied()
    }

    /// Whether `id`'s `Deleted(true)` won.
    pub fn is_tombstoned(&self, id: Id) -> bool {
        self.kinds.get(&id).is_some_and(|kind| {
            self.registers
                .get(&(id, deleted_key(*kind)))
                .is_some_and(|r| r.field.deleted_value() == Some(true))
        })
    }

    /// Every register of `id`, by field key.
    pub fn registers_of(&self, id: Id) -> impl Iterator<Item = &Register> {
        self.registers
            .range((Bound::Included(first_key(id)), Bound::Unbounded))
            .take_while(move |((i, _), _)| *i == id)
            .map(|(_, r)| r)
    }

    /// Every register, by `(id, field key)`.
    pub fn registers(&self) -> impl Iterator<Item = (Id, &Register)> {
        self.registers.iter().map(|((id, _), r)| (*id, r))
    }

    /// How many registers the replica holds.
    pub fn len(&self) -> usize {
        self.registers.len()
    }

    /// Every register as a change (a full re-send, or a pull from 0).
    pub fn to_changes(&self) -> Vec<Change> {
        self.registers
            .iter()
            .map(|((id, _), r)| Change {
                id: *id,
                field: r.field.clone(),
                hlc: r.hlc,
            })
            .collect()
    }

    /// The newest stamp held, for `HlcClock::observe` after a load.
    pub fn max_hlc(&self) -> Hlc {
        self.registers
            .values()
            .map(|r| r.hlc)
            .max()
            .unwrap_or(Hlc::ZERO)
    }

    pub fn is_empty(&self) -> bool {
        self.registers.is_empty()
    }

    /// The domain view of this space: every register fed through
    /// `SpaceData::apply` (server-owned data — name, members, profiles,
    /// agents — is filled in by the caller).
    pub fn materialize(&self) -> SpaceData {
        let writes: Vec<Write> = self
            .registers
            .iter()
            .map(|((id, _), r)| Write {
                id: *id,
                field: r.field.clone(),
            })
            .collect();
        let mut data = SpaceData::new(self.space);
        data.apply(&writes);
        data
    }
}

#[cfg(test)]
mod tests {
    use iwilldo_domain::{
        DayPlacement, FolderField, Home, LocalDate, ProjectField, TaskField, TemplateField,
    };

    use super::*;

    fn id(n: u128) -> Id {
        format!("{n:032x}").parse().unwrap()
    }

    fn hlc(wall_ms: i64, node: u64) -> Hlc {
        Hlc {
            wall_ms,
            counter: 0,
            node,
        }
    }

    fn change(id: Id, field: Field, hlc: Hlc) -> Change {
        Change { id, field, hlc }
    }

    fn title(s: &str) -> Field {
        Field::Task(TaskField::Title(s.into()))
    }

    fn reg(field: Field, hlc: Hlc) -> Register {
        Register { field, hlc }
    }

    #[test]
    fn newer_stamp_wins_and_equal_stamps_break_by_value() {
        let a = reg(title("a"), hlc(10, 1));
        let b = reg(title("b"), hlc(11, 1));
        assert!(wins(&b, &a) && !wins(&a, &b));
        let a2 = reg(title("a"), hlc(10, 1));
        let z2 = reg(title("z"), hlc(10, 1));
        assert!(wins(&z2, &a2) && !wins(&a2, &z2));
        assert!(!wins(&a2, &a2), "a register never beats itself");
    }

    #[test]
    fn true_tombstones_win_whatever_the_stamps() {
        let del = |v: bool, t: i64| reg(Field::Task(TaskField::Deleted(v)), hlc(t, 1));
        assert!(wins(&del(true, 1), &del(false, 100)));
        assert!(!wins(&del(false, 100), &del(true, 1)));
        assert!(wins(&del(true, 5), &del(true, 4)));
        assert!(wins(&del(false, 5), &del(false, 4)));
        assert!(!wins(&del(true, 5), &del(true, 5)));
    }

    #[test]
    fn tombstone_drops_and_rejects_other_registers() {
        let t = id(1);
        let mut r = SpaceReplica::new(id(99));
        assert_eq!(r.apply(&change(t, title("x"), hlc(1, 1))), Applied::Won);
        assert_eq!(
            r.apply(&change(t, Field::Task(TaskField::Deleted(true)), hlc(2, 1))),
            Applied::Won
        );
        assert_eq!(r.len(), 1);
        assert!(r.is_tombstoned(t));
        assert_eq!(
            r.apply(&change(t, title("late"), hlc(3, 2))),
            Applied::Rejected
        );
        assert_eq!(
            r.apply(&change(
                t,
                Field::Task(TaskField::Deleted(false)),
                hlc(9, 2)
            )),
            Applied::Rejected
        );
        assert_eq!(
            r.apply(&change(t, Field::Task(TaskField::Deleted(true)), hlc(1, 3))),
            Applied::Lost
        );
        assert_eq!(r.kind_of(t), Some(Kind::Task));

        // The other arrival order ends in the same state.
        let mut s = SpaceReplica::new(id(99));
        s.apply(&change(t, Field::Task(TaskField::Deleted(true)), hlc(2, 1)));
        assert_eq!(
            s.apply(&change(t, title("x"), hlc(1, 1))),
            Applied::Rejected
        );
        assert_eq!(r, s);
    }

    #[test]
    fn a_change_of_another_kind_is_rejected() {
        let x = id(7);
        let mut r = SpaceReplica::new(id(99));
        r.apply(&change(x, title("task"), hlc(1, 1)));
        let other = change(x, Field::Folder(FolderField::Title("f".into())), hlc(2, 1));
        assert_eq!(r.apply(&other), Applied::Rejected);
        assert_eq!(r.kind_of(x), Some(Kind::Task));
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn composite_registers_move_atomically() {
        let t = id(3);
        let home = |s: u128, k: &str| {
            Field::Task(TaskField::Home(Home {
                section: id(s),
                key: k.into(),
            }))
        };
        let mut r = SpaceReplica::new(id(99));
        r.apply(&change(t, home(10, "a"), hlc(5, 1)));
        r.apply(&change(t, home(20, "b"), hlc(5, 2)));
        assert_eq!(
            r.get(t, home(0, "x").key()).unwrap().field,
            home(20, "b"),
            "both parts come from one write"
        );
        let day = Field::Task(TaskField::Day(Some(DayPlacement {
            date: LocalDate::from_ymd(2026, 12, 21).unwrap(),
            key: "V".into(),
        })));
        r.apply(&change(t, day.clone(), hlc(6, 1)));
        assert_eq!(r.get(t, day.key()).unwrap().field, day);
    }

    #[test]
    fn to_changes_round_trips_and_max_hlc_is_the_newest() {
        let mut r = SpaceReplica::new(id(99));
        let p = id(4);
        let changes = [
            change(
                p,
                Field::Project(ProjectField::Title("P".into())),
                hlc(3, 1),
            ),
            change(p, Field::Project(ProjectField::Icon("x".into())), hlc(8, 2)),
            change(
                id(5),
                Field::Template(TemplateField::Start(
                    LocalDate::from_ymd(2026, 1, 1).unwrap(),
                )),
                hlc(4, 1),
            ),
        ];
        assert_eq!(r.apply_all(&changes).len(), 3);
        let mut s = SpaceReplica::new(id(99));
        s.apply_all(&r.to_changes());
        assert_eq!(r, s);
        assert_eq!(r.max_hlc(), hlc(8, 2));
        assert_eq!(SpaceReplica::new(id(1)).max_hlc(), Hlc::ZERO);
        assert_eq!(r.registers_of(p).count(), 2);
    }
}
