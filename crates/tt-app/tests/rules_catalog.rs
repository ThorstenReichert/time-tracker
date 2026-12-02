//! Given World / when Command / then Changes-and-data-or-error: the catalog commands (R1, R3,
//! R17). The port of tt-core's `decide_catalog.rs` onto the services
//! (changes/2026-12-02-simplify-core, plan step 3).

mod world;

use tt_app::Changes;
use tt_core::testing::ctx_berlin;
use tt_core::{
    Abbreviation, Client, ClientId, Command, Counters, DecimalSeparator, DomainError, ItemRef,
    Name, NameProblem, ProjectId, RoundingDirection, RoundingLevel, RoundingRule, RoundingUnit,
    SettingProblem, Settings, Snapshot, TaskId,
};
use world::{SnapshotExt, World, run, when};

fn ctx() -> tt_core::Ctx {
    ctx_berlin("2026-10-17T09:00")
}

fn create_client(name: &str) -> Command {
    Command::CreateClient {
        name: name.into(),
        abbreviation: None,
        rule: RoundingRule::default(),
    }
}

fn create_project(client: u64, name: &str) -> Command {
    Command::CreateProject {
        client: ClientId::new(client),
        name: name.into(),
        abbreviation: None,
    }
}

fn create_task(project: u64, name: &str) -> Command {
    Command::CreateTask {
        project: ProjectId::new(project),
        name: name.into(),
        abbreviation: None,
    }
}

/// Acme (1) with Web (1) and its task Review (1); Beta (2) with API (2).
fn acme_and_beta() -> World {
    run(
        World::empty(),
        &ctx(),
        [
            create_client("Acme"),
            create_project(1, "Web"),
            create_task(1, "Review"),
            create_client("Beta"),
            create_project(2, "API"),
        ],
    )
}

/// `when`, and the world with `cmd` applied, for the next step.
fn step(world: World, cmd: Command) -> (Changes, Snapshot, World) {
    let (changes, snapshot) = when(&world, &ctx(), cmd.clone()).unwrap();
    (changes, snapshot, run(world, &ctx(), [cmd]))
}

/// The IDs the next create of each kind gets (the snapshot holds no counters): a new client,
/// a project and a task under it, and a timer started on that project.
fn next_ids(world: &World) -> Counters {
    let world = run(world.clone(), &ctx(), [create_client("Zeta")]);
    let client = world.snapshot().catalog().client_called("zeta").unwrap().id;
    let world = run(world, &ctx(), [create_project(client.get(), "Zeta")]);
    let snapshot = world.snapshot();
    let project = snapshot
        .catalog()
        .project_called(client, "zeta")
        .unwrap()
        .id;
    let start = Command::Start {
        project,
        task: tt_core::TaskChoice::NoTask,
    };
    let s = run(world, &ctx(), [create_task(project.get(), "Zeta"), start]).snapshot();
    Counters {
        next_client: client.get(),
        next_project: project.get(),
        next_task: s.catalog().task_called(project, "zeta").unwrap().id.get(),
        next_entry: s.running().unwrap().id.get(),
    }
}

#[test]
fn create_client_emits_the_full_row_with_the_next_id() {
    let rule = RoundingRule {
        unit: RoundingUnit::M30,
        direction: RoundingDirection::Up,
        level: RoundingLevel::Client,
    };
    let cmd = Command::CreateClient {
        name: "  Acme ".into(),
        abbreviation: None,
        rule,
    };
    let (changes, snapshot) = when(&World::empty(), &ctx(), cmd.clone()).unwrap();
    assert_eq!(changes, Changes::CATALOG);
    assert_eq!(
        snapshot.catalog().client(ClientId::new(1)),
        Some(&Client {
            id: ClientId::new(1),
            name: Name::parse("Acme").unwrap(),
            abbreviation: None,
            rule,
            archived_at: None,
            created_at: ctx().now,
        })
    );
    let world = run(World::empty(), &ctx(), [cmd]);
    assert_eq!(next_ids(&world).next_client, 2);
}

#[test]
fn ids_increase_per_kind() {
    let world = acme_and_beta();
    let snapshot = world.snapshot();
    let c = snapshot.catalog();
    let clients: Vec<_> = c.clients().map(|c| c.id.get()).collect();
    let projects: Vec<_> = c.projects().map(|p| (p.id.get(), p.client.get())).collect();
    assert_eq!(clients, [1, 2]);
    assert_eq!(projects, [(1, 1), (2, 2)]);
    assert_eq!(
        next_ids(&world),
        Counters {
            next_client: 3,
            next_project: 3,
            next_task: 2,
            next_entry: 1
        }
    );
}

#[test]
fn client_names_are_unique_ignoring_case() {
    let err = when(&acme_and_beta(), &ctx(), create_client("ACME")).unwrap_err();
    assert_eq!(
        err,
        DomainError::DuplicateName {
            existing: ItemRef::Client(ClientId::new(1))
        }
    );
}

#[test]
fn invalid_names_are_rejected() {
    assert_eq!(
        when(&World::empty(), &ctx(), create_client(" ")).unwrap_err(),
        DomainError::InvalidName(NameProblem::Empty)
    );
}

#[test]
fn update_client_renames_and_changes_the_rule() {
    let rule = RoundingRule {
        unit: RoundingUnit::M6,
        ..RoundingRule::default()
    };
    let (changes, snapshot) = when(
        &acme_and_beta(),
        &ctx(),
        Command::UpdateClient {
            id: ClientId::new(1),
            name: "Acme GmbH".into(),
            abbreviation: None,
            rule,
        },
    )
    .unwrap();
    assert_eq!(changes, Changes::CATALOG);
    let acme = snapshot.catalog().client(ClientId::new(1)).unwrap();
    assert_eq!(acme.name, Name::parse("Acme GmbH").unwrap());
    assert_eq!(acme.abbreviation, None);
    assert_eq!((acme.name.as_str(), acme.rule), ("Acme GmbH", rule));
}

#[test]
fn a_case_only_rename_of_the_item_itself_is_allowed() {
    let (changes, _) = when(
        &acme_and_beta(),
        &ctx(),
        Command::UpdateClient {
            id: ClientId::new(1),
            name: "ACME".into(),
            abbreviation: None,
            rule: RoundingRule::default(),
        },
    )
    .unwrap();
    assert_eq!(changes, Changes::CATALOG);
    let (changes, _) = when(
        &acme_and_beta(),
        &ctx(),
        Command::UpdateTask {
            id: TaskId::new(1),
            name: "review".into(),
            abbreviation: None,
        },
    )
    .unwrap();
    assert_eq!(changes, Changes::CATALOG);
}

#[test]
fn renaming_to_another_items_name_is_rejected() {
    let err = when(
        &acme_and_beta(),
        &ctx(),
        Command::UpdateClient {
            id: ClientId::new(2),
            name: "acme".into(),
            abbreviation: None,
            rule: RoundingRule::default(),
        },
    )
    .unwrap_err();
    assert_eq!(
        err,
        DomainError::DuplicateName {
            existing: ItemRef::Client(ClientId::new(1))
        }
    );
}

#[test]
fn an_unchanged_update_emits_nothing() {
    let (changes, _) = when(
        &acme_and_beta(),
        &ctx(),
        Command::UpdateProject {
            id: ProjectId::new(1),
            name: "Web".into(),
            abbreviation: None,
        },
    )
    .unwrap();
    assert!(changes.is_empty());
}

#[test]
fn project_names_are_unique_per_client_only() {
    let world = acme_and_beta();
    // "API" exists under Beta, so it's free under Acme.
    assert!(when(&world, &ctx(), create_project(1, "API")).is_ok());
    assert_eq!(
        when(&world, &ctx(), create_project(2, "api")).unwrap_err(),
        DomainError::DuplicateName {
            existing: ItemRef::Project(ProjectId::new(2))
        }
    );
}

#[test]
fn task_names_are_unique_per_project_only() {
    let world = acme_and_beta();
    assert!(when(&world, &ctx(), create_task(2, "Review")).is_ok());
    assert_eq!(
        when(&world, &ctx(), create_task(1, " REVIEW ")).unwrap_err(),
        DomainError::DuplicateName {
            existing: ItemRef::Task(TaskId::new(1))
        }
    );
}

#[test]
fn unknown_parents_are_rejected() {
    let world = acme_and_beta();
    assert_eq!(
        when(&world, &ctx(), create_project(9, "X")).unwrap_err(),
        DomainError::UnknownClient(ClientId::new(9))
    );
    assert_eq!(
        when(&world, &ctx(), create_task(9, "X")).unwrap_err(),
        DomainError::UnknownProject(ProjectId::new(9))
    );
    assert_eq!(
        when(
            &world,
            &ctx(),
            Command::UpdateTask {
                id: TaskId::new(9),
                name: "X".into(),
                abbreviation: None,
            }
        )
        .unwrap_err(),
        DomainError::UnknownTask(TaskId::new(9))
    );
}

#[test]
fn settings_are_validated() {
    let world = acme_and_beta();
    let ok = Settings {
        hotkey: Some("Ctrl+Alt+K".into()),
        decimal_separator: DecimalSeparator::Comma,
        ..Settings::default()
    };
    let (changes, next) = when(
        &world,
        &ctx(),
        Command::UpdateSettings {
            settings: ok.clone(),
        },
    )
    .unwrap();
    assert_eq!(changes, Changes::SETTINGS);
    assert_eq!(next.catalog().settings(), &ok);

    let bad = |settings: Settings| {
        when(&world, &ctx(), Command::UpdateSettings { settings }).unwrap_err()
    };
    assert_eq!(
        bad(Settings {
            recents_n: 0,
            ..Settings::default()
        }),
        DomainError::InvalidSetting(SettingProblem::RecentsOutOfRange { max: 50 })
    );
    assert_eq!(
        bad(Settings {
            hotkey: Some(" ".into()),
            ..Settings::default()
        }),
        DomainError::InvalidSetting(SettingProblem::EmptyHotkey)
    );
    assert_eq!(
        bad(Settings {
            backup_keep: 0,
            ..Settings::default()
        }),
        DomainError::InvalidSetting(SettingProblem::BackupKeepOutOfRange { max: 1000 })
    );
    // R22: a relative folder would depend on the working directory.
    for relative in ["backups", r"OneDrive\TT", r"\TT", "C:TT", r"%OneDrive%\TT"] {
        assert_eq!(
            bad(Settings {
                backup_dir: Some(relative.into()),
                ..Settings::default()
            }),
            DomainError::InvalidSetting(SettingProblem::RelativeBackupDir),
            "{relative}"
        );
    }
    for full in [r"C:\Users\Me\OneDrive\TT", r"\\server\share\TT"] {
        let settings = Settings {
            backup_dir: Some(full.into()),
            ..Settings::default()
        };
        assert!(
            when(&world, &ctx(), Command::UpdateSettings { settings }).is_ok(),
            "{full}"
        );
    }
}

#[test]
fn a_rejected_command_changes_nothing() {
    let world = acme_and_beta();
    let before = world.snapshot();
    assert!(when(&world, &ctx(), create_client("acme")).is_err());
    assert_eq!(world.snapshot(), before);
}

#[test]
fn commands_and_events_serialise_as_tagged_plain_data() {
    let json = serde_json::to_string(&create_client("Acme")).unwrap();
    assert_eq!(
        json,
        r#"{"type":"CreateClient","name":"Acme","abbreviation":null,"rule":{"unit":15,"direction":"nearest","level":"project"}}"#
    );
    let snapshot = acme_and_beta().snapshot();
    let round_trip: Snapshot =
        serde_json::from_str(&serde_json::to_string(&snapshot).unwrap()).unwrap();
    assert_eq!(round_trip, snapshot);
}

// Abbreviations (R24) and the shared namespace of names and abbreviations (R1).

fn abbr(text: &str) -> Option<String> {
    Some(text.into())
}

fn update_project(id: u64, name: &str, abbreviation: Option<String>) -> Command {
    Command::UpdateProject {
        id: ProjectId::new(id),
        name: name.into(),
        abbreviation,
    }
}

/// Acme (1) with Web (1, "W") and its task Review (1, "Rev"), and Mobile (3).
fn with_abbreviations() -> World {
    run(
        acme_and_beta(),
        &ctx(),
        [
            update_project(1, "Web", abbr("W")),
            Command::UpdateTask {
                id: TaskId::new(1),
                name: "Review".into(),
                abbreviation: abbr("Rev"),
            },
            create_project(1, "Mobile"),
        ],
    )
}

const LONG: &str = "Northwind Instruments: adaptive signal calibration pipeline";

#[test]
fn an_abbreviation_is_set_on_create_and_changed_or_removed_on_update() {
    let (changes, snapshot, world) = step(
        acme_and_beta(),
        Command::CreateProject {
            client: ClientId::new(1),
            name: LONG.into(),
            abbreviation: abbr(" ASCP "),
        },
    );
    assert_eq!(changes, Changes::CATALOG);
    let project = snapshot.catalog().project(ProjectId::new(3)).unwrap();
    assert_eq!(
        project.abbreviation,
        Some(Abbreviation::parse("ASCP").unwrap())
    );
    assert_eq!(project.short_name(), "ASCP");

    let (changes, snapshot, world) = step(world, update_project(3, LONG, abbr("ascp2")));
    assert_eq!(changes, Changes::CATALOG);
    let project = snapshot.catalog().project(ProjectId::new(3)).unwrap();
    assert_eq!(project.name, Name::parse(LONG).unwrap());
    assert_eq!(
        project.abbreviation,
        Some(Abbreviation::parse("ascp2").unwrap())
    );
    // Blank text removes it.
    let (changes, snapshot, _) = step(world, update_project(3, LONG, abbr("  ")));
    assert_eq!(changes, Changes::CATALOG);
    let project = snapshot.catalog().project(ProjectId::new(3)).unwrap();
    assert_eq!(project.abbreviation, None);
    assert_eq!(project.short_name(), LONG);
}

#[test]
fn an_update_without_a_change_emits_nothing() {
    let world = with_abbreviations();
    let (changes, _) = when(&world, &ctx(), update_project(1, "Web", abbr("W"))).unwrap();
    assert!(changes.is_empty());
    let (changes, _) = when(&world, &ctx(), update_project(1, "Web", abbr("w"))).unwrap();
    assert_eq!(changes, Changes::CATALOG, "a case change is a change");
}

#[test]
fn an_abbreviation_may_not_clash_with_a_sibling_name_or_abbreviation() {
    let world = with_abbreviations();
    let web = ItemRef::Project(ProjectId::new(1));
    // New abbreviation vs a sibling's name and abbreviation, ignoring case.
    for clash in ["web", "w"] {
        assert_eq!(
            when(&world, &ctx(), update_project(3, "Mobile", abbr(clash))).unwrap_err(),
            DomainError::DuplicateAbbreviation { existing: web },
            "{clash}"
        );
    }
    // New name vs a sibling's abbreviation.
    assert_eq!(
        when(&world, &ctx(), update_project(3, "W", None)).unwrap_err(),
        DomainError::DuplicateName { existing: web }
    );
    assert_eq!(
        when(&world, &ctx(), create_project(1, "w")).unwrap_err(),
        DomainError::DuplicateName { existing: web }
    );
    // Tasks and clients follow the same rule.
    assert_eq!(
        when(&world, &ctx(), create_task(1, "REV")).unwrap_err(),
        DomainError::DuplicateName {
            existing: ItemRef::Task(TaskId::new(1))
        }
    );
    assert_eq!(
        when(
            &world,
            &ctx(),
            Command::CreateClient {
                name: "Gamma".into(),
                abbreviation: abbr("beta"),
                rule: RoundingRule::default(),
            }
        )
        .unwrap_err(),
        DomainError::DuplicateAbbreviation {
            existing: ItemRef::Client(ClientId::new(2))
        }
    );
}

#[test]
fn the_namespace_is_per_parent_and_an_item_may_reuse_its_own_name() {
    let world = with_abbreviations();
    // Another client's project may use the same abbreviation.
    assert!(when(&world, &ctx(), update_project(2, "API", abbr("W"))).is_ok());
    // An item's abbreviation may equal its own name.
    assert!(when(&world, &ctx(), update_project(1, "Web", abbr("WEB"))).is_ok());
    // A task created on the fly (R3) can't take a sibling's abbreviation as its name.
    assert_eq!(
        when(
            &world,
            &ctx(),
            Command::Start {
                project: ProjectId::new(1),
                task: tt_core::TaskChoice::New("rev".into()),
            }
        )
        .unwrap_err(),
        DomainError::DuplicateName {
            existing: ItemRef::Task(TaskId::new(1))
        }
    );
}

#[test]
fn abbreviations_take_up_to_50_characters() {
    let world = acme_and_beta();
    assert!(
        when(
            &world,
            &ctx(),
            update_project(1, "Web", abbr(&"x".repeat(50)))
        )
        .is_ok()
    );
}

#[test]
fn invalid_abbreviations_are_rejected() {
    let world = acme_and_beta();
    assert_eq!(
        when(
            &world,
            &ctx(),
            update_project(1, "Web", abbr(&"x".repeat(51)))
        )
        .unwrap_err(),
        DomainError::InvalidAbbreviation(NameProblem::TooLong {
            max: Abbreviation::MAX_CHARS
        })
    );
    assert_eq!(
        when(&world, &ctx(), update_project(1, "Web", abbr("a\nb"))).unwrap_err(),
        DomainError::InvalidAbbreviation(NameProblem::ControlCharacter)
    );
}

#[test]
fn archived_siblings_count_for_names_and_abbreviations() {
    // R1, R24, OQ-7: an archived item keeps its name and abbreviation.
    // Acme (1) with Old web (1, "OW", archived) and Mobile (2).
    let world = run(
        World::empty(),
        &ctx(),
        [
            create_client("Acme"),
            Command::CreateProject {
                client: ClientId::new(1),
                name: "Old web".into(),
                abbreviation: abbr("OW"),
            },
            create_project(1, "Mobile"),
            Command::ArchiveProject {
                id: ProjectId::new(1),
            },
        ],
    );
    let archived = ItemRef::Project(ProjectId::new(1));
    assert_eq!(
        when(&world, &ctx(), create_project(1, "ow")).unwrap_err(),
        DomainError::DuplicateName { existing: archived }
    );
    assert_eq!(
        when(&world, &ctx(), update_project(2, "Mobile", abbr("old web"))).unwrap_err(),
        DomainError::DuplicateAbbreviation { existing: archived }
    );
}

// R2a: archive and unarchive a project (changes/2026-11-05-archive-projects).

const WEB: ProjectId = ProjectId::new(1);

#[test]
fn archive_and_unarchive_a_project() {
    let (changes, snapshot, world) = step(acme_and_beta(), Command::ArchiveProject { id: WEB });
    assert_eq!(changes, Changes::CATALOG);
    assert_eq!(
        snapshot.catalog().project(WEB).unwrap().archived_at,
        Some(ctx().now)
    );
    assert!(!snapshot.catalog().is_project_active(WEB));
    assert!(!snapshot.catalog().is_task_active(TaskId::new(1)));

    // Archiving again changes nothing.
    assert_eq!(
        when(&world, &ctx(), Command::ArchiveProject { id: WEB })
            .unwrap()
            .0,
        Changes::default()
    );

    let (changes, snapshot, world) = step(world, Command::UnarchiveProject { id: WEB });
    assert_eq!(changes, Changes::CATALOG);
    assert_eq!(snapshot.catalog().project(WEB).unwrap().archived_at, None);
    assert!(snapshot.catalog().is_project_active(WEB));
    assert!(snapshot.catalog().is_task_active(TaskId::new(1)));

    // Unarchiving an active project changes nothing.
    assert_eq!(
        when(&world, &ctx(), Command::UnarchiveProject { id: WEB })
            .unwrap()
            .0,
        Changes::default()
    );
}

#[test]
fn archive_and_unarchive_an_unknown_project_are_rejected() {
    let missing = ProjectId::new(99);
    for cmd in [
        Command::ArchiveProject { id: missing },
        Command::UnarchiveProject { id: missing },
    ] {
        assert_eq!(
            when(&acme_and_beta(), &ctx(), cmd).unwrap_err(),
            DomainError::UnknownProject(missing)
        );
    }
}

#[test]
fn the_running_project_can_not_be_archived() {
    let running = run(
        acme_and_beta(),
        &ctx(),
        [Command::Start {
            project: WEB,
            task: tt_core::TaskChoice::NoTask,
        }],
    );
    assert_eq!(
        when(&running, &ctx(), Command::ArchiveProject { id: WEB }).unwrap_err(),
        DomainError::ProjectRunning { project: WEB }
    );
    // Another project can be archived while the timer runs.
    assert!(
        when(
            &running,
            &ctx(),
            Command::ArchiveProject {
                id: ProjectId::new(2)
            }
        )
        .is_ok()
    );
}

#[test]
fn an_archived_project_gets_no_new_tasks_but_can_be_renamed() {
    let world = run(
        acme_and_beta(),
        &ctx(),
        [Command::ArchiveProject { id: WEB }],
    );
    assert_eq!(
        when(&world, &ctx(), create_task(1, "Docs")).unwrap_err(),
        DomainError::Archived {
            item: ItemRef::Project(WEB)
        }
    );
    let rename = Command::UpdateProject {
        id: WEB,
        name: "Old web".into(),
        abbreviation: None,
    };
    assert!(when(&world, &ctx(), rename).is_ok());
}

#[test]
fn an_archived_project_keeps_its_name_and_unarchives_as_it_was() {
    // OQ-7: the name stays taken while archived, so unarchiving can't clash.
    let world = run(
        acme_and_beta(),
        &ctx(),
        [Command::ArchiveProject { id: WEB }],
    );
    assert_eq!(
        when(&world, &ctx(), create_project(1, "web")).unwrap_err(),
        DomainError::DuplicateName {
            existing: ItemRef::Project(WEB)
        }
    );
    let (_, after) = when(&world, &ctx(), Command::UnarchiveProject { id: WEB }).unwrap();
    assert_eq!(
        after.catalog().project(WEB),
        acme_and_beta().snapshot().catalog().project(WEB)
    );
}

// R2g, R2h: archive and unarchive a client (changes/2026-11-05-archive-clients).

const ACME: ClientId = ClientId::new(1);

#[test]
fn archive_and_unarchive_a_client() {
    let (changes, snapshot, world) = step(acme_and_beta(), Command::ArchiveClient { id: ACME });
    assert_eq!(changes, Changes::CATALOG);
    assert_eq!(
        snapshot.catalog().client(ACME).unwrap().archived_at,
        Some(ctx().now)
    );
    // Its projects and tasks are inactive through the client; the other client's aren't.
    assert!(!snapshot.catalog().is_client_active(ACME));
    assert!(!snapshot.catalog().is_project_active(WEB));
    assert!(!snapshot.catalog().is_task_active(TaskId::new(1)));
    assert!(snapshot.catalog().is_project_active(ProjectId::new(2)));
    // The project's own flag is untouched.
    assert_eq!(snapshot.catalog().project(WEB).unwrap().archived_at, None);

    // Archiving again changes nothing.
    assert_eq!(
        when(&world, &ctx(), Command::ArchiveClient { id: ACME })
            .unwrap()
            .0,
        Changes::default()
    );

    let (changes, snapshot, world) = step(world, Command::UnarchiveClient { id: ACME });
    assert_eq!(changes, Changes::CATALOG);
    assert_eq!(snapshot.catalog().client(ACME).unwrap().archived_at, None);
    assert!(snapshot.catalog().is_project_active(WEB));
    assert!(snapshot.catalog().is_task_active(TaskId::new(1)));

    // Unarchiving an active client changes nothing.
    assert_eq!(
        when(&world, &ctx(), Command::UnarchiveClient { id: ACME })
            .unwrap()
            .0,
        Changes::default()
    );
}

#[test]
fn archive_and_unarchive_an_unknown_client_are_rejected() {
    let missing = ClientId::new(99);
    for cmd in [
        Command::ArchiveClient { id: missing },
        Command::UnarchiveClient { id: missing },
    ] {
        assert_eq!(
            when(&acme_and_beta(), &ctx(), cmd).unwrap_err(),
            DomainError::UnknownClient(missing)
        );
    }
}

#[test]
fn a_client_can_not_be_archived_while_the_timer_runs_on_its_project() {
    let running = run(
        acme_and_beta(),
        &ctx(),
        [Command::Start {
            project: WEB,
            task: tt_core::TaskChoice::NoTask,
        }],
    );
    assert_eq!(
        when(&running, &ctx(), Command::ArchiveClient { id: ACME }).unwrap_err(),
        DomainError::ClientRunning { client: ACME }
    );
    // Another client can be archived while the timer runs.
    assert!(
        when(
            &running,
            &ctx(),
            Command::ArchiveClient {
                id: ClientId::new(2)
            }
        )
        .is_ok()
    );
}

#[test]
fn unarchiving_a_client_keeps_its_separately_archived_projects_archived() {
    // R2g: the client's archive state and the projects' own are independent.
    let snapshot = run(
        acme_and_beta(),
        &ctx(),
        [
            create_project(1, "Portal"),
            Command::ArchiveProject {
                id: ProjectId::new(3),
            },
            Command::ArchiveClient { id: ACME },
            Command::UnarchiveClient { id: ACME },
        ],
    )
    .snapshot();
    assert!(snapshot.catalog().is_project_active(WEB));
    assert!(!snapshot.catalog().is_project_active(ProjectId::new(3)));
    assert_eq!(
        snapshot
            .catalog()
            .project(ProjectId::new(3))
            .unwrap()
            .archived_at,
        Some(ctx().now)
    );
}

#[test]
fn an_archived_client_gets_no_new_projects_or_tasks_but_can_be_edited() {
    // R2h.
    let world = run(
        acme_and_beta(),
        &ctx(),
        [Command::ArchiveClient { id: ACME }],
    );
    let archived = DomainError::Archived {
        item: ItemRef::Client(ACME),
    };
    assert_eq!(
        when(&world, &ctx(), create_project(1, "Portal")).unwrap_err(),
        archived
    );
    assert_eq!(
        when(&world, &ctx(), create_task(1, "Docs")).unwrap_err(),
        archived
    );
    let edit = Command::UpdateClient {
        id: ACME,
        name: "Acme Old".into(),
        abbreviation: Some("AO".into()),
        rule: RoundingRule::default(),
    };
    assert!(when(&world, &ctx(), edit).is_ok());
}

#[test]
fn an_archived_client_keeps_its_name_and_unarchives_as_it_was() {
    // OQ-7: the name stays taken while archived, so unarchiving can't clash.
    let world = run(
        acme_and_beta(),
        &ctx(),
        [Command::ArchiveClient { id: ACME }],
    );
    assert_eq!(
        when(&world, &ctx(), create_client("ACME")).unwrap_err(),
        DomainError::DuplicateName {
            existing: ItemRef::Client(ACME)
        }
    );
    let (_, after) = when(&world, &ctx(), Command::UnarchiveClient { id: ACME }).unwrap();
    assert_eq!(after.catalog(), acme_and_beta().snapshot().catalog());
}
