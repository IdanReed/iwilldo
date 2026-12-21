//! Port of the fork's `apps/slices/src/space/projectTree.test.ts` (every
//! test but the cut backup one), plus property tests: the tree is always
//! acyclic after repair, and moves keep it so.

mod common;

use std::collections::BTreeMap;

use common::*;
use iwilldo_domain::ops::{
    NewProject, TreePlacement, create_folder, create_project, delete_folders, delete_projects,
    move_tree_node,
};
use iwilldo_domain::query::{TreeNode, ancestors, tree};
use iwilldo_domain::{ErrorKind, Id, SpaceData};

/// The tree as the fork's `shape`: `name` or `name[children…]`.
fn shape(space: &SpaceData, label: &dyn Fn(Id) -> String) -> String {
    fn render(nodes: &[TreeNode], parent: Option<Id>, label: &dyn Fn(Id) -> String) -> String {
        nodes
            .iter()
            .filter(|n| n.parent == parent)
            .map(|n| {
                let children = render(nodes, Some(n.id), label);
                if children.is_empty() {
                    label(n.id)
                } else {
                    format!("{}[{}]", label(n.id), children)
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
    render(&tree(space), None, label)
}

fn named(space: &SpaceData) -> String {
    shape(space, &name)
}

#[test]
fn repairs_orphans_cycles_and_inbox_parents_the_same_way_in_any_order() {
    // `projectTree.test.ts:90`.
    let base = space().with_inbox();
    let inbox = inbox_project(&base);
    let mut rows = vec![
        folder("f", None, "a"),
        folder("x", Some("y"), "f"),
        folder("y", Some("x"), "g"),
    ];
    let mut projects = vec![
        {
            let mut p = project("p", "b");
            p.parent = Some(id("f"));
            p
        },
        project("legacy", "c"),
        {
            let mut p = project("orphan", "d");
            p.parent = Some(id("deleted"));
            p
        },
        {
            let mut p = project("underInbox", "e");
            p.parent = Some(inbox);
            p
        },
        {
            let mut p = project("sub", "h");
            p.parent = Some(id("p"));
            p
        },
    ];
    let expected = "f[p[sub]], legacy, orphan, underInbox, x[y]";
    let mut forward = base.clone();
    for f in &rows {
        forward = forward.with_folder(f.clone());
    }
    for p in &projects {
        forward = forward.with_project(p.clone());
    }
    assert_eq!(named(&forward), expected);
    rows.reverse();
    projects.reverse();
    let mut backward = base;
    for p in &projects {
        backward = backward.with_project(p.clone());
    }
    for f in &rows {
        backward = backward.with_folder(f.clone());
    }
    assert_eq!(named(&backward), expected);
}

#[test]
fn orders_folders_and_projects_under_one_parent_by_key_then_id() {
    // `projectTree.test.ts:115`.
    let space = space()
        .with_project(project("p2", "b"))
        .with_folder(folder("f", None, "b"))
        .with_project(project("p1", "a"));
    assert_eq!(named(&space), "p1, f, p2");
}

/// A space with an inbox whose tree nodes are created through the ops, and
/// the names of the ids they got.
struct TreeEnv {
    env: Env,
    space: SpaceData,
    names: BTreeMap<Id, String>,
}

impl TreeEnv {
    fn new() -> TreeEnv {
        TreeEnv {
            env: Env::default(),
            space: space().with_inbox(),
            names: BTreeMap::new(),
        }
    }

    fn id(&self, name: &str) -> Id {
        *self
            .names
            .iter()
            .find(|(_, n)| *n == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .0
    }

    fn parent(&self, parent: Option<&str>) -> Option<Id> {
        parent.map(|p| self.id(p))
    }

    fn add_project(&mut self, name: &str, parent: Option<&str>, last: bool) {
        let parent = self.parent(parent);
        let created = create_project(
            &self.space,
            &mut self.env.ctx(),
            NewProject {
                title: name.into(),
                icon: String::new(),
                color: None,
                placement: TreePlacement::Under { parent, last },
            },
        )
        .unwrap();
        self.space.apply(&created.writes);
        self.names.insert(created.id, name.to_owned());
    }

    fn add_folder(&mut self, name: &str, parent: Option<&str>, last: bool) {
        let parent = self.parent(parent);
        let created = create_folder(
            &self.space,
            &mut self.env.ctx(),
            name,
            TreePlacement::Under { parent, last },
        )
        .unwrap();
        self.space.apply(&created.writes);
        self.names.insert(created.id, name.to_owned());
    }

    fn move_node(&mut self, name: &str, placement: TreePlacement) -> Result<(), String> {
        let node = self.id(name);
        let writes = move_tree_node(&self.space, &mut self.env.ctx(), node, placement)
            .map_err(|e| e.message)?;
        self.space.apply(&writes);
        Ok(())
    }

    fn under(&self, parent: Option<&str>, last: bool) -> TreePlacement {
        TreePlacement::Under {
            parent: self.parent(parent),
            last,
        }
    }

    fn beside(&self, sibling: &str, after: bool) -> TreePlacement {
        TreePlacement::Beside {
            sibling: self.id(sibling),
            after,
        }
    }

    fn shape(&self) -> String {
        shape(&self.space, &|id| {
            self.names.get(&id).cloned().unwrap_or_else(|| name(id))
        })
    }
}

#[test]
fn puts_projects_and_folders_created_first_above_every_sibling() {
    // `projectTree.test.ts:129`.
    let mut t = TreeEnv::new();
    t.add_folder("f", None, true);
    t.add_project("p", Some("f"), true);
    t.add_folder("g", None, false);
    t.add_project("q", Some("f"), false);
    t.add_project("r", None, false);
    assert_eq!(t.shape(), "r, g, f[q, p]");
}

#[test]
fn appends_new_projects_and_folders_after_everything_at_the_root() {
    // `projectTree.test.ts:157`.
    let mut t = TreeEnv::new();
    t.add_project("p1", None, true);
    t.add_folder("f", None, true);
    t.add_project("p2", None, true);
    assert_eq!(t.shape(), "p1, f, p2");
}

#[test]
fn moves_nodes_into_parents_and_next_to_siblings() {
    // `projectTree.test.ts:165`.
    let mut t = TreeEnv::new();
    t.add_folder("f", None, true);
    for p in ["a", "b", "c"] {
        t.add_project(p, None, true);
    }
    t.move_node("a", t.under(Some("f"), true)).unwrap();
    t.move_node("c", t.beside("a", false)).unwrap();
    t.move_node("b", t.under(Some("a"), false)).unwrap();
    assert_eq!(t.shape(), "f[c, a[b]]");
    let up: Vec<String> = ancestors(&t.space, t.id("b"))
        .into_iter()
        .map(|id| t.names[&id].clone())
        .collect();
    assert_eq!(up, ["f", "a"]);

    t.move_node("a", t.under(None, false)).unwrap();
    assert_eq!(t.shape(), "a[b], f[c]");
}

#[test]
fn refuses_to_move_a_node_into_itself_or_under_the_inbox() {
    // `projectTree.test.ts:213`.
    let mut t = TreeEnv::new();
    t.add_folder("f", None, true);
    t.add_folder("g", Some("f"), true);
    assert_eq!(
        t.move_node("f", t.under(Some("g"), true)),
        Err("Cannot move a folder or project into itself".into())
    );
    assert_eq!(
        t.move_node("f", t.under(Some("f"), true)),
        Err("Cannot move a folder or project into itself".into())
    );
    let inbox = inbox_project(&t.space);
    let f = t.id("f");
    let err = move_tree_node(
        &t.space,
        &mut t.env.ctx(),
        f,
        TreePlacement::Under {
            parent: Some(inbox),
            last: true,
        },
    )
    .unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (ErrorKind::NotFound, "Parent not found")
    );
    let err = move_tree_node(
        &t.space,
        &mut t.env.ctx(),
        inbox,
        TreePlacement::Under {
            parent: None,
            last: true,
        },
    )
    .unwrap_err();
    assert_eq!(err.message, "Project or folder not found");
    let err = move_tree_node(
        &t.space,
        &mut t.env.ctx(),
        f,
        TreePlacement::Beside {
            sibling: id("nope"),
            after: true,
        },
    )
    .unwrap_err();
    assert_eq!(err.message, "Sibling not found");
    assert_eq!(t.shape(), "f[g]");
    // Next to itself: nothing to do.
    t.move_node("g", t.beside("g", true)).unwrap();
    assert_eq!(t.shape(), "f[g]");
}

#[test]
fn deleting_a_folder_or_project_lifts_its_children_into_its_place() {
    // `projectTree.test.ts:258`.
    let mut t = TreeEnv::new();
    t.add_project("before", None, true);
    t.add_folder("f", None, true);
    t.add_project("after", None, true);
    t.add_project("a", Some("f"), true);
    t.add_folder("g", Some("f"), true);
    t.add_project("b", Some("g"), true);
    t.add_project("c", Some("f"), true);

    let doomed = [t.id("f"), t.id("g")];
    let writes = delete_folders(&t.space, &mut t.env.ctx(), &doomed).unwrap();
    t.space.apply(&writes);
    assert_eq!(t.shape(), "before, a, b, c, after");

    t.move_node("b", t.under(Some("a"), true)).unwrap();
    let doomed = [t.id("a")];
    let writes = delete_projects(&t.space, &mut t.env.ctx(), &doomed).unwrap();
    t.space.apply(&writes);
    assert_eq!(t.shape(), "before, b, c, after");
}

#[test]
fn moves_next_to_siblings_that_share_an_order_key() {
    // `projectTree.test.ts:304`.
    let mut env = Env::default();
    let mut space = space()
        .with_folder(folder("a", None, "a0"))
        .with_folder(folder("b", None, "a0"))
        .with_folder(folder("c", None, "a1"));
    let writes = move_tree_node(
        &space,
        &mut env.ctx(),
        id("c"),
        TreePlacement::Beside {
            sibling: id("a"),
            after: true,
        },
    )
    .unwrap();
    space.apply(&writes);
    assert_eq!(named(&space), "a, c, b");
}

#[test]
fn deletes_a_folder_whose_next_sibling_shares_its_order_key() {
    // `projectTree.test.ts:320`.
    let mut env = Env::default();
    let mut space = space()
        .with_folder(folder("a", None, "a0"))
        .with_folder(folder("b", None, "a0"))
        .with_folder(folder("child", Some("a"), "a0"));
    let writes = delete_folders(&space, &mut env.ctx(), &[id("a")]).unwrap();
    space.apply(&writes);
    assert_eq!(named(&space), "child, b");
}

#[test]
fn moving_out_of_a_repaired_cycle_keeps_the_rest_where_it_was_shown() {
    // `projectTree.test.ts:330`.
    let mut env = Env::default();
    let mut cyclic = space()
        .with_folder(folder("a", Some("b"), "a0"))
        .with_folder(folder("b", Some("a"), "a1"))
        .with_folder(folder("c", None, "a2"));
    assert_eq!(named(&cyclic), "a[b], c");
    let mut acyclic = space()
        .with_folder(folder("a", None, "a0"))
        .with_folder(folder("b", Some("a"), "a1"))
        .with_folder(folder("c", None, "a2"));
    for space in [&mut cyclic, &mut acyclic] {
        let writes = move_tree_node(
            space,
            &mut env.ctx(),
            id("b"),
            TreePlacement::Under {
                parent: Some(id("c")),
                last: true,
            },
        )
        .unwrap();
        space.apply(&writes);
    }
    assert_eq!(named(&cyclic), "a, c[b]");
    assert_eq!(named(&cyclic), named(&acyclic));
    // The break is stored: `a` stays at the root for good.
    assert_eq!(cyclic.folders[&id("a")].parent, None);
}

#[test]
fn creating_under_a_missing_or_inbox_parent_is_refused() {
    let mut t = TreeEnv::new();
    let inbox = inbox_project(&t.space);
    for parent in [inbox, id("nope")] {
        let err = create_folder(
            &t.space,
            &mut t.env.ctx(),
            "x",
            TreePlacement::Under {
                parent: Some(parent),
                last: true,
            },
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotFound);
        assert_eq!(err.message, format!("folder or project {parent} not found"));
    }
    t.add_folder("f", None, true);
    t.add_project("p", None, true);
    // Folders nest under projects too.
    t.add_folder("g", Some("p"), true);
    assert_eq!(t.shape(), "f, p[g]");
}

// ───────────────────────────── properties ─────────────────────────────

/// Checks that `tree` lists every folder and non-inbox project exactly once,
/// depth-first, with parents before children and consistent depths.
fn assert_well_formed(space: &SpaceData) {
    let nodes = tree(space);
    let expected = space.folders.len() + space.projects.values().filter(|p| !p.inbox).count();
    assert_eq!(nodes.len(), expected);
    let mut depth_of: BTreeMap<Id, u32> = BTreeMap::new();
    for node in &nodes {
        assert!(
            depth_of.insert(node.id, node.depth).is_none(),
            "listed twice"
        );
        match node.parent {
            None => assert_eq!(node.depth, 0),
            Some(p) => assert_eq!(depth_of.get(&p), Some(&(node.depth - 1)), "parent first"),
        }
    }
}

fn random_tree(rng: &mut Rng) -> SpaceData {
    let mut space = space().with_inbox();
    let inbox = inbox_project(&space);
    let names: Vec<String> = (0..rng.below(9) + 1).map(|i| format!("n{i}")).collect();
    for n in &names {
        let parent = match rng.below(4) {
            0 => None,
            1 => Some(inbox),
            2 => Some(id("gone")),
            _ => Some(id(&names[rng.below(names.len())])),
        };
        let key = rng.key();
        if rng.chance(50) {
            let mut f = folder(n, None, &key);
            f.parent = parent;
            space = space.with_folder(f);
        } else {
            let mut p = project(n, &key);
            p.parent = parent;
            space = space.with_project(p);
        }
    }
    space
}

#[test]
fn prop_the_tree_is_acyclic_after_repair_and_after_moves() {
    let mut rng = Rng(21);
    let mut env = Env::default();
    for _ in 0..1_500 {
        let mut space = random_tree(&mut rng);
        assert_well_formed(&space);
        for _ in 0..5 {
            let nodes: Vec<Id> = tree(&space).iter().map(|n| n.id).collect();
            let node = *rng.pick(&nodes).unwrap();
            let other = *rng.pick(&nodes).unwrap();
            let placement = if rng.chance(50) {
                TreePlacement::Under {
                    parent: rng.chance(70).then_some(other),
                    last: rng.chance(50),
                }
            } else {
                TreePlacement::Beside {
                    sibling: other,
                    after: rng.chance(50),
                }
            };
            match move_tree_node(&space, &mut env.ctx(), node, placement) {
                Ok(writes) => {
                    space.apply(&writes);
                    // The move landed: the node is where it was asked to be.
                    let after = tree(&space);
                    let moved = after.iter().find(|n| n.id == node).unwrap();
                    match placement {
                        TreePlacement::Under { parent, .. } => assert_eq!(moved.parent, parent),
                        TreePlacement::Beside { sibling, .. } if sibling != node => {
                            let s = after.iter().find(|n| n.id == sibling).unwrap();
                            assert_eq!(moved.parent, s.parent);
                        }
                        TreePlacement::Beside { .. } => {}
                    }
                }
                Err(e) => assert_eq!(e.message, "Cannot move a folder or project into itself"),
            }
            assert_well_formed(&space);
            // Every shown parent chain ends at the root.
            let shown: BTreeMap<Id, Option<Id>> =
                tree(&space).iter().map(|n| (n.id, n.parent)).collect();
            for &start in shown.keys() {
                let mut seen = 0;
                let mut current = Some(start);
                while let Some(c) = current {
                    seen += 1;
                    assert!(seen <= shown.len(), "cycle");
                    current = shown[&c];
                }
            }
        }
    }
}

#[test]
fn prop_deleting_tree_nodes_keeps_every_other_node() {
    let mut rng = Rng(22);
    let mut env = Env::default();
    for _ in 0..1_000 {
        let mut space = random_tree(&mut rng);
        let nodes: Vec<Id> = tree(&space).iter().map(|n| n.id).collect();
        let folders: Vec<Id> = nodes
            .iter()
            .copied()
            .filter(|n| space.folders.contains_key(n))
            .collect();
        let doomed: Vec<Id> = folders.into_iter().filter(|_| rng.chance(40)).collect();
        let writes = delete_folders(&space, &mut env.ctx(), &doomed).unwrap();
        space.apply(&writes);
        assert_well_formed(&space);
        let left: Vec<Id> = tree(&space).iter().map(|n| n.id).collect();
        let mut expected: Vec<Id> = nodes.into_iter().filter(|n| !doomed.contains(n)).collect();
        expected.sort();
        let mut left_sorted = left.clone();
        left_sorted.sort();
        assert_eq!(left_sorted, expected);
    }
}
