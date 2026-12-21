//! The sidebar tree of folders and projects (`projectTree.ts`): repair on
//! read, cycle breaks stored on write, moves and lifting children out of
//! deleted nodes.

use std::collections::{BTreeMap, BTreeSet};

use crate::fields::{Field, FolderField, ProjectField, Write};
use crate::ids::Id;
use crate::order_key::{keys_between, spread_keys};
use crate::space::SpaceData;

/// The tree as shown: each node's repaired parent and each parent's children
/// by `(key, id)`. The inbox is never a node.
pub(crate) struct Tree {
    pub parent: BTreeMap<Id, Option<Id>>,
    pub children: BTreeMap<Option<Id>, Vec<Id>>,
}

/// A folder or a non-inbox project: `(stored parent, key)`.
fn node(space: &SpaceData, id: Id) -> Option<(Option<Id>, &str)> {
    if let Some(f) = space.folders.get(&id) {
        return Some((f.parent, f.key.as_str()));
    }
    space
        .projects
        .get(&id)
        .filter(|p| !p.inbox)
        .map(|p| (p.parent, p.key.as_str()))
}

pub(crate) fn key(space: &SpaceData, id: Id) -> &str {
    node(space, id).map_or("", |(_, key)| key)
}

/// `projectTreeParentsOf` + `childrenByParent`: a missing or inbox parent
/// puts a node at the root; a parent cycle is broken at its smallest id,
/// which goes to the root. The same on every replica, in any order.
pub(crate) fn build(space: &SpaceData) -> Tree {
    let ids: BTreeSet<Id> = space
        .folders
        .keys()
        .copied()
        .chain(space.projects.values().filter(|p| !p.inbox).map(|p| p.id))
        .collect();
    let mut parent: BTreeMap<Id, Option<Id>> = ids
        .iter()
        .map(|&id| {
            let stored = node(space, id).and_then(|(p, _)| p);
            (id, stored.filter(|p| ids.contains(p)))
        })
        .collect();

    let mut done: BTreeSet<Id> = BTreeSet::new();
    for &start in &ids {
        let mut path: Vec<Id> = Vec::new();
        let mut on_path: BTreeSet<Id> = BTreeSet::new();
        let mut current = Some(start);
        while let Some(id) = current {
            if done.contains(&id) {
                break;
            }
            if !on_path.insert(id) {
                let from = path.iter().position(|p| *p == id).expect("on path");
                let breaker = *path[from..].iter().min().expect("non-empty cycle");
                parent.insert(breaker, None);
                break;
            }
            path.push(id);
            current = parent[&id];
        }
        done.extend(path);
    }

    let mut children: BTreeMap<Option<Id>, Vec<Id>> = BTreeMap::new();
    for (&id, &p) in &parent {
        children.entry(p).or_default().push(id);
    }
    for siblings in children.values_mut() {
        siblings.sort_by(|a, b| (key(space, *a), a).cmp(&(key(space, *b), b)));
    }
    Tree { parent, children }
}

impl Tree {
    pub fn children_of(&self, parent: Option<Id>) -> &[Id] {
        self.children.get(&parent).map_or(&[], Vec::as_slice)
    }

    /// Whether `node` is `ancestor` or lies under it, as the tree shows them.
    pub fn is_within(&self, ancestor: Id, node: Id) -> bool {
        let mut current = Some(node);
        while let Some(id) = current {
            if id == ancestor {
                return true;
            }
            current = self.parent.get(&id).copied().flatten();
        }
        false
    }

    /// Every node depth-first: `(id, depth, parent)`.
    ///
    /// Iterative, with the path on the heap: the tree comes from synced
    /// data, and a recursion per level would let a deep enough chain of
    /// folders overflow the stack (review M1 #4). Every other walk here is
    /// a loop too.
    pub fn flatten(&self) -> Vec<(Id, u32, Option<Id>)> {
        let mut out = Vec::with_capacity(self.parent.len());
        // One entry per open level: its parent, its depth and the siblings
        // still to visit.
        let mut path: Vec<(Option<Id>, u32, std::slice::Iter<'_, Id>)> =
            vec![(None, 0, self.children_of(None).iter())];
        while let Some((parent, depth, siblings)) = path.last_mut() {
            let (parent, depth) = (*parent, *depth);
            match siblings.next() {
                Some(&id) => {
                    out.push((id, depth, parent));
                    path.push((Some(id), depth + 1, self.children_of(Some(id)).iter()));
                }
                None => {
                    path.pop();
                }
            }
        }
        out
    }
}

fn parent_write(space: &SpaceData, id: Id, parent: Option<Id>) -> Write {
    let field = if space.folders.contains_key(&id) {
        Field::Folder(FolderField::Parent(parent))
    } else {
        Field::Project(ProjectField::Parent(parent))
    };
    Write { id, field }
}

fn key_write(space: &SpaceData, id: Id, key: String) -> Write {
    let field = if space.folders.contains_key(&id) {
        Field::Folder(FolderField::Key(key))
    } else {
        Field::Project(ProjectField::Key(key))
    };
    Write { id, field }
}

/// `treeRowsForWrite`: every repaired cycle edge stored as `parent = None`,
/// so the node can't jump back under its old parent once the cycle is gone.
pub(crate) fn repair_writes(space: &SpaceData, tree: &Tree) -> Vec<Write> {
    tree.parent
        .iter()
        .filter(|&(&id, &shown)| {
            let stored = node(space, id).and_then(|(p, _)| p);
            shown.is_none() && stored.is_some_and(|p| tree.parent.contains_key(&p))
        })
        .map(|(&id, _)| parent_write(space, id, None))
        .collect()
}

/// `writeChildren`: writes `ordered` as the children of `parent`, giving the
/// `moved` rows their parent and keys between their unmoved neighbours; if
/// any run of moved rows has no room (siblings sharing a key), the whole
/// list is re-keyed in its shown order.
pub(crate) fn write_children(
    space: &SpaceData,
    parent: Option<Id>,
    ordered: &[Id],
    moved: &BTreeSet<Id>,
) -> Vec<Write> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < ordered.len() {
        if moved.contains(&ordered[i]) {
            let start = i;
            while i + 1 < ordered.len() && moved.contains(&ordered[i + 1]) {
                i += 1;
            }
            runs.push((start, i + 1));
        }
        i += 1;
    }
    let fitted: Option<Vec<Vec<String>>> = runs
        .iter()
        .map(|&(start, end)| {
            let before = start.checked_sub(1).map(|j| key(space, ordered[j]));
            let after = ordered.get(end).map(|&id| key(space, id));
            keys_between(before, after, end - start)
        })
        .collect();

    let mut writes = Vec::new();
    match fitted {
        Some(keys) => {
            for (&(start, end), keys) in runs.iter().zip(keys) {
                for (&id, key) in ordered[start..end].iter().zip(keys) {
                    writes.push(parent_write(space, id, parent));
                    writes.push(key_write(space, id, key));
                }
            }
        }
        None => {
            for (&id, key) in ordered.iter().zip(spread_keys(ordered.len())) {
                if moved.contains(&id) {
                    writes.push(parent_write(space, id, parent));
                }
                writes.push(key_write(space, id, key));
            }
        }
    }
    writes
}

/// `liftProjectTreeChildren`: the children of nodes about to be deleted move
/// into their place under the nearest surviving ancestor, in shown order.
pub(crate) fn lift_children(space: &SpaceData, tree: &Tree, deleted: &BTreeSet<Id>) -> Vec<Write> {
    let order: BTreeMap<Id, usize> = tree
        .flatten()
        .into_iter()
        .enumerate()
        .map(|(i, (id, _, _))| (id, i))
        .collect();

    // Lifted rows, grouped by the topmost deleted ancestor whose place they take.
    let mut lifted: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    for &id in tree.parent.keys() {
        if deleted.contains(&id) {
            continue;
        }
        let mut top = None;
        let mut current = tree.parent[&id];
        while let Some(p) = current {
            if !deleted.contains(&p) {
                break;
            }
            top = Some(p);
            current = tree.parent.get(&p).copied().flatten();
        }
        if let Some(top) = top {
            lifted.entry(top).or_default().push(id);
        }
    }
    if lifted.is_empty() {
        return Vec::new();
    }
    for group in lifted.values_mut() {
        group.sort_by_key(|id| order[id]);
    }

    let parents: BTreeSet<Option<Id>> = lifted
        .keys()
        .map(|top| tree.parent.get(top).copied().flatten())
        .collect();
    let moved: BTreeSet<Id> = lifted.values().flatten().copied().collect();
    let mut writes = Vec::new();
    for parent in parents {
        let ordered: Vec<Id> = tree
            .children_of(parent)
            .iter()
            .flat_map(|id| {
                if deleted.contains(id) {
                    lifted.get(id).cloned().unwrap_or_default()
                } else {
                    vec![*id]
                }
            })
            .collect();
        writes.extend(write_children(space, parent, &ordered, &moved));
    }
    writes
}
