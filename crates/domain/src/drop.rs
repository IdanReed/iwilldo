//! Drop rules (ADR 0002 §Gestures): the fork's `canDropModel` and
//! `appHandleDrop`/`appHandleDropMany` (`docs/fork/ordering-and-moves.md`
//! §5), owned by the domain so every shell and every gesture (pointer drag,
//! `Ctrl-hjkl`, cut + paste, the mobile schedule sheet) decides the same way.
//! Shells report `(sources, target, edge)`; nothing else.

use crate::date::LocalDate;
use crate::fields::Write;
use crate::ids::Id;
use crate::ops::Ctx;
use crate::space::SpaceData;

/// A dragged row, as the list it is shown in sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropSource {
    /// A task row in a section (or a search result, the trash excluded).
    Task(Id),
    /// A task's row in its day (`id` = the task).
    DayEntry(Id),
    /// A task's row in the stash (`id` = the task).
    StashEntry(Id),
    Template(Id),
    Checklist(Id),
    Section(Id),
}

/// Where it was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropTarget {
    Task(Id),
    DayEntry(Id),
    StashEntry(Id),
    Template(Id),
    Checklist(Id),
    /// The checklist container of a task or template (`role: "checklist"`).
    TaskChecklist(Id),
    TemplateChecklist(Id),
    /// A section header.
    Section(Id),
    /// A project in the sidebar: its first section.
    Project(Id),
    /// A day column / header.
    Day(LocalDate),
    /// The stash column / header.
    Stash,
}

/// Row targets: `Top` = before, `Bottom` = after. Containers (section,
/// project, day, stash, checklist container): `Top` = prepend, `Bottom` =
/// append.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Edge {
    #[default]
    Top,
    Bottom,
}

/// `canDropModel` over current rows: false if either side is missing or the
/// fork's acceptance matrix rejects it (§5.2), including "already in that
/// section/day", self drops and drops onto another appearance of the same
/// task. A stash entry dropped anywhere but the stash is judged as its task.
pub fn can_drop(space: &SpaceData, source: DropSource, target: DropTarget) -> bool {
    let _ = (space, source, target);
    todo!("A-domain")
}

/// `appHandleDropMany`: each accepted source is dropped in turn (order
/// preserved as the fork does, iterating in reverse when prepending into a
/// container or inserting after a row), each against the working copy left
/// by the previous one; rejected sources are skipped. Effects per target are
/// §5.3's table: a stash entry leaving the stash loses its stash position; a
/// day entry dropped into the stash loses its day; a day entry dropped on a
/// section/project/task row moves its task and keeps the day.
pub fn drop(
    space: &SpaceData,
    ctx: &mut Ctx,
    sources: &[DropSource],
    target: DropTarget,
    edge: Edge,
) -> Vec<Write> {
    let _ = (space, ctx, sources, target, edge);
    todo!("A-domain")
}
