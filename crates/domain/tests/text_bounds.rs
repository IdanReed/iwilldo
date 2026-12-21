//! Review M1 #5: operations accepted titles, texts and icons that the sync
//! bounds reject (`iwilldo_sync`'s `validate_shape`: one line and 1 KiB for
//! titles, 16 KiB for descriptions), so the core's `stamp`, the device store
//! or the server refused the batch with a raw sync message. Now every
//! operation joins line breaks in one-line texts with a space (as the
//! importer does, mig-5) and refuses an over-long text with a readable
//! `Invalid`, without writes.

mod common;

use common::*;
use iwilldo_domain::capture::parse_capture;
use iwilldo_domain::fields::{
    ChecklistField, Field, FolderField, ProjectField, SectionField, TaskField, TemplateField,
};
use iwilldo_domain::ops::{
    NewProject, NewTask, ProjectPatch, TaskPatch, TemplatePatch, TreePlacement, add_checklist_item,
    convert_to_template, create_folder, create_project, create_section, create_task,
    edit_checklist_item, rename_folder, rename_section, update_project, update_tasks,
    update_template,
};
use iwilldo_domain::text::{MAX_TEXT_LEN, MAX_TITLE_LEN};
use iwilldo_domain::{ChecklistParent, DomainResult, ErrorKind, Id, SpaceData, Write};

const TITLE_TOO_LONG: &str = "Title is too long (max 1024 bytes)";
const DESCRIPTION_TOO_LONG: &str = "Description is too long (max 16384 bytes)";

/// A space with a project, a section, a task, a template and a checklist
/// item, all named `x`-something.
fn fixture() -> SpaceData {
    space()
        .with_inbox()
        .with_project(project("proj", "V"))
        .with_folder(folder("fold", None, "a"))
        .with_section(section("sect", "proj", "V"))
        .with_task(task("task", "sect", "V"))
        .with_template(template("tmpl", "sect", "W"))
        .with_item(checklist_item(
            "item",
            ChecklistParent::Task(id("task")),
            "V",
        ))
}

/// The one write of `entity`'s register `name` among `writes`.
fn written(writes: &[Write], entity: Id, name: &str) -> Field {
    let found: Vec<&Write> = writes
        .iter()
        .filter(|w| w.id == entity && w.field.key().name == name)
        .collect();
    assert_eq!(found.len(), 1, "{name}: {writes:?}");
    found[0].field.clone()
}

fn assert_invalid<T: std::fmt::Debug>(result: DomainResult<T>, message: &str) {
    match result {
        Err(e) => {
            assert_eq!(e.kind, ErrorKind::Invalid, "{e:?}");
            assert_eq!(e.message, message);
        }
        Ok(v) => panic!("accepted: {v:?}"),
    }
}

/// Inputs every one-line text is tried with: line breaks of each kind, and
/// the byte bound (with a multi-byte character across it).
fn multi_line() -> &'static str {
    "  first\r\nsecond\nthird\rfourth  "
}
const JOINED: &str = "first second third fourth";

fn max_title() -> String {
    "x".repeat(MAX_TITLE_LEN)
}

fn over_title() -> String {
    // 1025 bytes in 513 characters.
    "é".repeat(MAX_TITLE_LEN / 2) + "x"
}

#[test]
fn task_titles_and_descriptions() {
    let space = fixture();
    let mut env = Env::default();
    let new = |title: &str, description: &str| NewTask {
        title: title.to_owned(),
        description: description.to_owned(),
        section: Some(id("sect")),
        ..NewTask::default()
    };
    let created = create_task(&space, &mut env.ctx(), new(multi_line(), "")).unwrap();
    assert_eq!(
        written(&created.writes, created.id, "title"),
        Field::Task(TaskField::Title(JOINED.into()))
    );
    create_task(
        &space,
        &mut env.ctx(),
        new(&max_title(), &"d".repeat(MAX_TEXT_LEN)),
    )
    .unwrap();
    assert_invalid(
        create_task(&space, &mut env.ctx(), new(&over_title(), "")),
        TITLE_TOO_LONG,
    );
    assert_invalid(
        create_task(
            &space,
            &mut env.ctx(),
            new("ok", &"d".repeat(MAX_TEXT_LEN + 1)),
        ),
        DESCRIPTION_TOO_LONG,
    );
    // Descriptions keep their lines.
    let created = create_task(&space, &mut env.ctx(), new("ok", "a\nb")).unwrap();
    assert_eq!(
        written(&created.writes, created.id, "description"),
        Field::Task(TaskField::Description("a\nb".into()))
    );

    let patch = |title: Option<String>, description: Option<String>| {
        vec![(
            id("task"),
            TaskPatch {
                title,
                description,
                ..TaskPatch::default()
            },
        )]
    };
    let writes = update_tasks(
        &space,
        &mut env.ctx(),
        &patch(Some(multi_line().into()), None),
    )
    .unwrap();
    assert_eq!(
        written(&writes, id("task"), "title"),
        Field::Task(TaskField::Title(JOINED.into()))
    );
    assert_invalid(
        update_tasks(&space, &mut env.ctx(), &patch(Some(over_title()), None)),
        TITLE_TOO_LONG,
    );
    assert_invalid(
        update_tasks(
            &space,
            &mut env.ctx(),
            &patch(None, Some("d".repeat(MAX_TEXT_LEN + 1))),
        ),
        DESCRIPTION_TOO_LONG,
    );
    // A line break alone is an empty title.
    assert_invalid(
        update_tasks(&space, &mut env.ctx(), &patch(Some("\r\n".into()), None)),
        "title is empty",
    );
}

#[test]
fn quick_capture_goes_through_the_same_bounds() {
    let space = fixture();
    let mut env = Env::default();
    let capture = parse_capture("buy\nmilk @today", env.today, &space).unwrap();
    let created = create_task(&space, &mut env.ctx(), capture.into_new_task()).unwrap();
    assert_eq!(
        written(&created.writes, created.id, "title"),
        Field::Task(TaskField::Title("buy milk".into()))
    );
    let capture = parse_capture(&"x".repeat(MAX_TITLE_LEN + 1), env.today, &space).unwrap();
    assert_invalid(
        create_task(&space, &mut env.ctx(), capture.into_new_task()),
        TITLE_TOO_LONG,
    );
}

#[test]
fn template_titles_descriptions_and_rules() {
    let space = fixture();
    let mut env = Env::default();
    let patch = |f: &dyn Fn(&mut TemplatePatch)| {
        let mut p = TemplatePatch::default();
        f(&mut p);
        p
    };
    let writes = update_template(
        &space,
        &mut env.ctx(),
        id("tmpl"),
        patch(&|p| p.title = Some(multi_line().into())),
    )
    .unwrap();
    assert_eq!(
        written(&writes, id("tmpl"), "title"),
        Field::Template(TemplateField::Title(JOINED.into()))
    );
    assert_invalid(
        update_template(
            &space,
            &mut env.ctx(),
            id("tmpl"),
            patch(&|p| p.title = Some(over_title())),
        ),
        TITLE_TOO_LONG,
    );
    assert_invalid(
        update_template(
            &space,
            &mut env.ctx(),
            id("tmpl"),
            patch(&|p| p.description = Some("d".repeat(MAX_TEXT_LEN + 1))),
        ),
        DESCRIPTION_TOO_LONG,
    );
    let long_rule = format!(
        "FREQ=DAILY;INTERVAL=1;BYMONTH={}",
        "1,".repeat(MAX_TEXT_LEN)
    );
    assert_invalid(
        update_template(
            &space,
            &mut env.ctx(),
            id("tmpl"),
            patch(&|p| p.rule = Some(long_rule.clone())),
        ),
        "Rule is too long (max 16384 bytes)",
    );
    assert_invalid(
        convert_to_template(&space, &mut env.ctx(), id("task"), &long_rule),
        "Rule is too long (max 16384 bytes)",
    );
}

#[test]
fn checklist_texts() {
    let space = fixture();
    let mut env = Env::default();
    let parent = ChecklistParent::Task(id("task"));
    let created = add_checklist_item(
        &space,
        &mut env.ctx(),
        parent,
        multi_line(),
        iwilldo_domain::ops::Position::Last,
    )
    .unwrap();
    assert_eq!(
        written(&created.writes, created.id, "text"),
        Field::Checklist(ChecklistField::Text(JOINED.into()))
    );
    assert_invalid(
        add_checklist_item(
            &space,
            &mut env.ctx(),
            parent,
            &over_title(),
            iwilldo_domain::ops::Position::Last,
        ),
        "Checklist item is too long (max 1024 bytes)",
    );
    let writes = edit_checklist_item(&space, &mut env.ctx(), id("item"), multi_line()).unwrap();
    assert_eq!(
        written(&writes, id("item"), "text"),
        Field::Checklist(ChecklistField::Text(JOINED.into()))
    );
    assert_invalid(
        edit_checklist_item(&space, &mut env.ctx(), id("item"), &over_title()),
        "Checklist item is too long (max 1024 bytes)",
    );
}

#[test]
fn project_folder_and_section_titles_and_icons() {
    let space = fixture();
    let mut env = Env::default();
    let new = |title: &str, icon: &str| NewProject {
        title: title.to_owned(),
        icon: icon.to_owned(),
        color: None,
        placement: TreePlacement::Under {
            parent: None,
            last: true,
        },
    };
    let created = create_project(&space, &mut env.ctx(), new(multi_line(), "🌱\n")).unwrap();
    assert_eq!(
        written(&created.writes, created.id, "title"),
        Field::Project(ProjectField::Title(JOINED.into()))
    );
    assert!(created.writes.iter().any(|w| matches!(
        &w.field,
        Field::Project(ProjectField::Icon(icon)) if icon == "🌱"
    )));
    assert_invalid(
        create_project(&space, &mut env.ctx(), new(&over_title(), "")),
        TITLE_TOO_LONG,
    );
    assert_invalid(
        create_project(&space, &mut env.ctx(), new("ok", &over_title())),
        "Icon is too long (max 1024 bytes)",
    );
    let patch = |title: Option<String>, icon: Option<String>| ProjectPatch {
        title,
        icon,
        ..ProjectPatch::default()
    };
    let writes = update_project(
        &space,
        &mut env.ctx(),
        id("proj"),
        patch(Some(multi_line().into()), Some("a\nb".into())),
    )
    .unwrap();
    assert_eq!(
        written(&writes, id("proj"), "title"),
        Field::Project(ProjectField::Title(JOINED.into()))
    );
    assert_eq!(
        written(&writes, id("proj"), "icon"),
        Field::Project(ProjectField::Icon("a b".into()))
    );
    assert_invalid(
        update_project(
            &space,
            &mut env.ctx(),
            id("proj"),
            patch(Some(over_title()), None),
        ),
        TITLE_TOO_LONG,
    );
    assert_invalid(
        update_project(
            &space,
            &mut env.ctx(),
            id("proj"),
            patch(None, Some(over_title())),
        ),
        "Icon is too long (max 1024 bytes)",
    );

    let root = TreePlacement::Under {
        parent: None,
        last: true,
    };
    let created = create_folder(&space, &mut env.ctx(), multi_line(), root).unwrap();
    assert_eq!(
        written(&created.writes, created.id, "title"),
        Field::Folder(FolderField::Title(JOINED.into()))
    );
    assert_invalid(
        create_folder(&space, &mut env.ctx(), &over_title(), root),
        TITLE_TOO_LONG,
    );
    let writes = rename_folder(&space, &mut env.ctx(), id("fold"), multi_line()).unwrap();
    assert_eq!(
        written(&writes, id("fold"), "title"),
        Field::Folder(FolderField::Title(JOINED.into()))
    );
    assert_invalid(
        rename_folder(&space, &mut env.ctx(), id("fold"), &over_title()),
        TITLE_TOO_LONG,
    );

    let last = iwilldo_domain::ops::Position::Last;
    let created = create_section(&space, &mut env.ctx(), id("proj"), multi_line(), last).unwrap();
    assert_eq!(
        written(&created.writes, created.id, "title"),
        Field::Section(SectionField::Title(JOINED.into()))
    );
    assert_invalid(
        create_section(&space, &mut env.ctx(), id("proj"), &over_title(), last),
        TITLE_TOO_LONG,
    );
    let writes = rename_section(&space, &mut env.ctx(), id("sect"), multi_line()).unwrap();
    assert_eq!(
        written(&writes, id("sect"), "title"),
        Field::Section(SectionField::Title(JOINED.into()))
    );
    assert_invalid(
        rename_section(&space, &mut env.ctx(), id("sect"), &max_title().repeat(2)),
        TITLE_TOO_LONG,
    );
    // Exactly the bound is fine everywhere.
    rename_section(&space, &mut env.ctx(), id("sect"), &max_title()).unwrap();
    rename_folder(&space, &mut env.ctx(), id("fold"), &max_title()).unwrap();
}
