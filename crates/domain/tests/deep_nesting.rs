//! Review M1 #4: `Tree::flatten` recursed once per level, so a chain of
//! nested folders (about 20 000 in a release build) overflowed the stack of
//! the thread that built the sidebar: the server's worker (aborting the
//! whole process) and every device. Every tree walk is iterative; these
//! tests run each tree operation over a 100 000-deep chain (and a cycle of
//! that length) on a thread with a small stack.

mod common;

use common::*;
use iwilldo_domain::SpaceData;
use iwilldo_domain::ops::{
    NewProject, TreePlacement, create_folder, create_project, delete_folders, move_tree_node,
};
use iwilldo_domain::query::{ancestors, tree};

const DEPTH: usize = 100_000;

/// Far less than any depth-proportional recursion over `DEPTH` levels needs.
const STACK: usize = 256 * 1024;

fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(f)
        .expect("spawns")
        .join()
        .expect("no panic");
}

fn folder_name(i: usize) -> String {
    format!("f{i:07}")
}

/// `f0000000` at the root, each next folder inside the previous one; with
/// `cycle`, the root's parent is the deepest folder.
fn chain(cycle: bool) -> SpaceData {
    let mut space = space();
    for i in 0..DEPTH {
        let parent = i.checked_sub(1).map(folder_name);
        space = space.with_folder(folder(&folder_name(i), parent.as_deref(), "V"));
    }
    if cycle {
        let root = id(&folder_name(0));
        space.folders.get_mut(&root).unwrap().parent = Some(id(&folder_name(DEPTH - 1)));
    }
    space
}

#[test]
fn a_deep_chain_of_folders_never_overflows_the_stack() {
    on_small_stack(|| {
        let space = chain(false);
        let deepest = id(&folder_name(DEPTH - 1));
        let middle = id(&folder_name(DEPTH / 2));

        let nodes = tree(&space);
        assert_eq!(nodes.len(), DEPTH);
        assert_eq!(nodes.last().unwrap().id, deepest);
        assert_eq!(nodes.last().unwrap().depth as usize, DEPTH - 1);
        assert_eq!(ancestors(&space, deepest).len(), DEPTH - 1);

        let mut env = Env::default();
        // Creating under the deepest folder.
        let created = create_folder(
            &space,
            &mut env.ctx(),
            "leaf",
            TreePlacement::Under {
                parent: Some(deepest),
                last: true,
            },
        )
        .unwrap();
        let grown = space.applied(&created.writes);
        assert_eq!(ancestors(&grown, created.id).len(), DEPTH);
        let project = create_project(
            &space,
            &mut env.ctx(),
            NewProject {
                title: "deep".into(),
                icon: String::new(),
                color: None,
                placement: TreePlacement::Under {
                    parent: Some(deepest),
                    last: true,
                },
            },
        )
        .unwrap();
        assert_eq!(
            ancestors(&space.applied(&project.writes), project.id).len(),
            DEPTH
        );

        // Moving the deepest folder to the root, and a middle one under the
        // deepest (into itself: refused).
        let moved = move_tree_node(
            &space,
            &mut env.ctx(),
            deepest,
            TreePlacement::Under {
                parent: None,
                last: true,
            },
        )
        .unwrap();
        assert!(ancestors(&space.applied(&moved), deepest).is_empty());
        assert!(
            move_tree_node(
                &space,
                &mut env.ctx(),
                middle,
                TreePlacement::Under {
                    parent: Some(deepest),
                    last: true,
                },
            )
            .is_err()
        );

        // Deleting a middle folder lifts its child into its place.
        let writes = delete_folders(&space, &mut env.ctx(), &[middle]).unwrap();
        let after = space.applied(&writes);
        assert_eq!(tree(&after).len(), DEPTH - 1);
        assert_eq!(ancestors(&after, deepest).len(), DEPTH - 2);
        // Deleting every other folder of the chain.
        let every_other: Vec<_> = (0..DEPTH).step_by(2).map(|i| id(&folder_name(i))).collect();
        let writes = delete_folders(&space, &mut env.ctx(), &every_other).unwrap();
        let after = space.applied(&writes);
        assert_eq!(tree(&after).len(), DEPTH / 2);
        assert_eq!(ancestors(&after, deepest).len(), DEPTH / 2 - 1);
    });
}

#[test]
fn a_cycle_as_long_as_the_chain_is_repaired_without_recursion() {
    on_small_stack(|| {
        let space = chain(true);
        let nodes = tree(&space);
        assert_eq!(nodes.len(), DEPTH);
        // Broken at its smallest id, which goes to the root.
        assert_eq!(nodes[0].id, id(&folder_name(0)));
        assert_eq!(nodes[0].parent, None);
        assert_eq!(
            ancestors(&space, id(&folder_name(DEPTH - 1))).len(),
            DEPTH - 1
        );
        let mut env = Env::default();
        let writes = move_tree_node(
            &space,
            &mut env.ctx(),
            id(&folder_name(DEPTH - 1)),
            TreePlacement::Under {
                parent: None,
                last: false,
            },
        )
        .unwrap();
        let after = space.applied(&writes);
        assert_eq!(tree(&after).len(), DEPTH);
        assert!(ancestors(&after, id(&folder_name(DEPTH - 1))).is_empty());
    });
}
