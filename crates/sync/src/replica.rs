//! One space's registers (ADR 0002 §Registers).

use std::collections::BTreeMap;

use iwilldo_domain::{Field, FieldKey, Id, Kind, SpaceData, SpaceId};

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

/// The merge rule: does `new` replace `old` in a register?
/// - `Deleted` registers: `true` wins whatever the stamps (a tombstone is
///   final); between equal booleans, the newer stamp.
/// - Otherwise the newer HLC wins; on equal HLCs the larger value, compared
///   by its canonical JSON, wins.
///
/// Commutative and idempotent: every replica ends at the same value.
pub fn wins(new: &Register, old: &Register) -> bool {
    let _ = (new, old);
    todo!("A-sync")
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
    pub fn apply(&mut self, change: &Change) -> Applied {
        let _ = change;
        todo!("A-sync")
    }

    /// Merges changes in order; returns those that won.
    pub fn apply_all<'a>(&mut self, changes: impl IntoIterator<Item = &'a Change>) -> Vec<Change> {
        let _ = changes;
        todo!("A-sync")
    }

    pub fn get(&self, id: Id, key: FieldKey) -> Option<&Register> {
        self.registers.get(&(id, key))
    }

    pub fn kind_of(&self, id: Id) -> Option<Kind> {
        self.kinds.get(&id).copied()
    }

    /// Every register as a change (a full re-send, or a pull from 0).
    pub fn to_changes(&self) -> Vec<Change> {
        let _ = self;
        todo!("A-sync")
    }

    /// The newest stamp held, for `HlcClock::observe` after a load.
    pub fn max_hlc(&self) -> Hlc {
        let _ = self;
        todo!("A-sync")
    }

    pub fn is_empty(&self) -> bool {
        self.registers.is_empty()
    }

    /// The domain view of this space: every register fed through
    /// `SpaceData::apply` (server-owned data — name, members, profiles,
    /// agents — is filled in by the caller).
    pub fn materialize(&self) -> SpaceData {
        let _ = self;
        todo!("A-sync")
    }
}
