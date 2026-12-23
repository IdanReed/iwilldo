//! One sentence per command, for the help overlay and `iwilldo keys`. The
//! core's labels name commands; these say what they do (the fork's
//! semantics, ADR 0003 §Commands by row).

use iwilldo_core::CommandId;

/// What `command` does, in one sentence.
pub fn doc(command: CommandId) -> &'static str {
    use CommandId::*;
    match command {
        FocusDown => "Focus the next row; past a list's end, the next list.",
        FocusUp => "Focus the previous row; past a list's start, the previous list.",
        FocusLeft => "Focus the column to the left, at the same row.",
        FocusRight => "Focus the column to the right, at the same row.",
        ExtendDown => "Extend the selection down from the focused row.",
        ExtendUp => "Extend the selection up from the focused row.",
        ToggleSelect => "Add the focused row to the selection, or remove it.",
        Escape => {
            "Clear the selection, then a pending cut, then close the open editor, dialog or pane, then clear the focus."
        }
        Open => "Edit a task's title, open a project, fold a folder, or go to a search result.",
        MoveDown => "Move the task down, or into the next list.",
        MoveUp => "Move the task up, or into the previous list.",
        MoveLeft => "Move the task to an earlier day; off the plan's left edge, unschedule it.",
        MoveRight => "Schedule the task from the left side; in the plan, move it to a later day.",
        NewBelow => {
            "Add a task after the focused one, in the same list; in the tree, a project after the focused one (from the Inbox, at the top)."
        }
        NewAbove => {
            "Add a task before the focused one, in the same list; in the tree, a project before the focused one (from the Inbox, at the top)."
        }
        EditTitle => "Edit the focused task's title.",
        EditDescription => "Edit the focused task's description (Markdown).",
        AddChecklistItem => "Add a checklist item to the focused task.",
        QuickAdd => {
            "Name a task, then place it: arrows pick the list, Enter adds it, t adds it to today."
        }
        ToggleDone => "Mark the task done, or not done.",
        NatureRed => "Mark the task as a must-do (red).",
        NatureGreen => "Mark the task as nice-to-do (green).",
        NatureUnknown => "Clear the task's nature.",
        PickDate => "Schedule the task on a date you pick.",
        ScheduleToday => "Schedule the task for today.",
        Unschedule => "Take the task off its day (a stashed task stays stashed).",
        Stash => "Stash the task; from a day row, also take it off that day.",
        MoveToProject => "Move the task to the end of another project's section.",
        ConvertToTemplate => "Make the task a recurring template (pick its rule).",
        Assign => "Assign the task to a member, or to anyone.",
        RollOverdue => "Move every overdue unfinished task to today.",
        RemoveFromList => {
            "Remove from this list: trash from a section, unschedule from a day, unstash from the stash, delete a template, item or project."
        }
        Trash => "Move the task to the trash, whichever list shows it.",
        RestoreFromTrash => "Restore the task from the trash.",
        Copy => "Copy the selected tasks (and their titles as text).",
        Cut => "Cut the selected tasks; paste moves them.",
        Paste => "Paste copied tasks as new ones, or move cut ones, after the focused row.",
        Undo => "Undo the last change made on this device.",
        Redo => "Redo the last undone change.",
        Search => "Search titles and descriptions (prefix match).",
        ActionMenu => "Open the actions for the focused row or the selection.",
        Help => "Show the keyboard shortcuts.",
        ToggleStash => "Open or close the stash beside the selected project.",
        ToggleDetail => "Show or hide the detail pane for the focused task.",
        ToggleSources => "Show or hide the sources pane.",
        ToggleZen => "Hide the sources and detail panes, or bring them back.",
        TogglePlanMode => "Step the plan through today, week, 2 weeks and month.",
        PlanToday => "Plan today (with what is overdue).",
        PlanWeek => "Plan one week.",
        PlanTwoWeeks => "Plan two weeks.",
        PlanMonth => "Plan a month.",
        ToggleSplit => "Put the plan beside the sources, or below them.",
        GrowPlan => "Give the plan more of the window.",
        ShrinkPlan => "Give the plan less of the window.",
        ResetSplit => "Give the plan its default size again.",
        RotateSources => "Turn the source's lists: under each other or side by side.",
        RotatePlan => "Turn the plan's days: under each other or side by side.",
        PrevWeek => "Show the previous week (or month).",
        NextWeek => "Show the next week (or month).",
        ThisWeek => "Show the current week (or month).",
        ToggleYours => "In a shared space, show only your tasks, or everyone's.",
        OpenTrash => "Open the trash (restore or purge).",
        OpenSettings => "Open settings: account, spaces, members, tokens, layout, themes.",
        Sync => "Sync with the server now.",
        ToggleDoneFold => "Fold or unfold the focused section's done tasks.",
    }
}
