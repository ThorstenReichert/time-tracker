//! Migrations and the SQL backstops (plan.md step 5). The backstops are fed rows the services
//! would never write, to prove the database rejects them on its own.

use tempfile::TempDir;
use tt_core::{
    Abbreviation, Catalog, Client, ClientId, Counters, Entry, EntryId, Instant, Name, Project,
    ProjectId, RoundingRule, Task, TaskId, check_catalog,
};
use tt_store::{Db, IdKind, MIGRATIONS, Store, StoreError};

fn fresh() -> (TempDir, Store) {
    let dir = TempDir::new().unwrap();
    let (mut store, info) = Store::open(&dir.path().join("t.db"), MIGRATIONS).unwrap();
    assert!(!info.existed);
    assert_eq!(info.pending_migrations, MIGRATIONS.len());
    store.migrate().unwrap();
    (dir, store)
}

fn at(seconds: i64) -> Instant {
    Instant::from_unix_seconds(seconds).unwrap()
}

fn name(text: &str) -> Name {
    Name::parse(text).unwrap()
}

fn client(db: &Db<'_>, text: &str) -> Result<ClientId, StoreError> {
    let id = ClientId::new(db.take_id(IdKind::Client)?);
    db.insert_client(&Client {
        id,
        name: name(text),
        abbreviation: None,
        rule: RoundingRule::default(),
        archived_at: None,
        created_at: at(0),
    })?;
    Ok(id)
}

fn project(
    db: &Db<'_>,
    client: ClientId,
    text: &str,
    abbreviation: Option<&str>,
) -> Result<ProjectId, StoreError> {
    let id = ProjectId::new(db.take_id(IdKind::Project)?);
    db.insert_project(&Project {
        id,
        client,
        name: name(text),
        abbreviation: abbreviation.map(|a| Abbreviation::parse(a).unwrap()),
        archived_at: None,
        created_at: at(0),
    })?;
    Ok(id)
}

fn task(db: &Db<'_>, project: ProjectId, text: &str) -> Result<TaskId, StoreError> {
    let id = TaskId::new(db.take_id(IdKind::Task)?);
    db.insert_task(&Task {
        id,
        project,
        name: name(text),
        abbreviation: None,
        archived_at: None,
        created_at: at(0),
    })?;
    Ok(id)
}

/// Acme (1) / Web (1) with task Review (1); Beta (2) / API (2).
fn catalog(store: &mut Store) -> Catalog {
    store
        .write(|db| {
            let acme = client(db, "Acme")?;
            let web = project(db, acme, "Web", None)?;
            task(db, web, "Review")?;
            let beta = client(db, "Beta")?;
            project(db, beta, "API", None)?;
            db.catalog()
        })
        .unwrap()
}

fn running(id: u64, project: u64, task: Option<u64>, start: i64) -> Entry {
    Entry {
        id: EntryId::new(id),
        project: ProjectId::new(project),
        task: task.map(TaskId::new),
        start: at(start),
        end: None,
        note: None,
        created_at: at(start),
        updated_at: at(start),
    }
}

fn insert(store: &mut Store, entry: Entry) -> Result<(), StoreError> {
    store.write(|db| db.insert_entry(&entry))
}

fn entries(store: &Store) -> Vec<Entry> {
    store.read(|db| db.all_entries()).unwrap()
}

fn is_constraint(err: StoreError) -> bool {
    matches!(
        err,
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

#[test]
fn migrations_run_once_and_are_recorded() {
    let (dir, store) = fresh();
    drop(store);
    let (_, info) = Store::open(&dir.path().join("t.db"), MIGRATIONS).unwrap();
    assert!(info.existed);
    assert_eq!(info.pending_migrations, 0);
}

#[test]
fn an_empty_database_reads_as_empty() {
    let (_dir, store) = fresh();
    let (catalog, counters) = store
        .read(|db| Ok::<_, StoreError>((db.catalog()?, db.counters()?)))
        .unwrap();
    assert_eq!(catalog, Catalog::default());
    assert_eq!(counters, Counters::default());
    assert!(entries(&store).is_empty());
    check_catalog(&catalog, &counters).unwrap();
}

#[test]
fn backstop_one_running_entry() {
    let (_dir, mut store) = fresh();
    catalog(&mut store);
    insert(&mut store, running(1, 1, None, 1_000)).unwrap();
    let err = insert(&mut store, running(2, 2, None, 2_000)).unwrap_err();
    assert!(is_constraint(err));
}

#[test]
fn backstop_names_unique_ignoring_ascii_case() {
    let (_dir, mut store) = fresh();
    let catalog = catalog(&mut store);
    let mut acme = catalog.client(ClientId::new(1)).unwrap().clone();
    acme.id = ClientId::new(3);
    acme.name = name("ACME");
    let err = store.write(|db| db.insert_client(&acme)).unwrap_err();
    assert!(is_constraint(err));
}

#[test]
fn backstop_task_belongs_to_the_entrys_project() {
    let (_dir, mut store) = fresh();
    catalog(&mut store);
    // Task 1 belongs to project 1, not 2.
    let err = insert(&mut store, running(1, 2, Some(1), 1_000)).unwrap_err();
    assert!(is_constraint(err));
    // Without a task, the composite key is skipped.
    insert(&mut store, running(1, 2, None, 1_000)).unwrap();
}

#[test]
fn backstop_end_after_start() {
    let (_dir, mut store) = fresh();
    catalog(&mut store);
    insert(&mut store, running(1, 1, None, 1_000)).unwrap();
    let err = store
        .write(|db| db.stop_entry(EntryId::new(1), at(1_000), at(1_000)))
        .unwrap_err();
    assert!(is_constraint(err));
}

#[test]
fn a_failing_write_rolls_back_the_whole_transaction() {
    let (_dir, mut store) = fresh();
    let before = catalog(&mut store);
    let err = store
        .write(|db| {
            db.insert_entry(&running(1, 1, None, 1_000))?;
            db.insert_entry(&running(2, 2, None, 2_000))
        })
        .unwrap_err();
    assert!(is_constraint(err));
    assert!(entries(&store).is_empty());
    assert_eq!(store.read(|db| db.catalog()).unwrap(), before);
}

#[test]
fn an_update_of_a_missing_row_is_an_error() {
    let (_dir, mut store) = fresh();
    catalog(&mut store);
    let err = store
        .write(|db| db.delete_entry(EntryId::new(42)))
        .unwrap_err();
    assert!(matches!(err, StoreError::RowMissing("entry", 42)));
}

#[test]
fn a_switch_writes_in_order_stop_then_start() {
    // The order the tracking service writes in: stop, then the new task, then the new entry,
    // so the one-running-entry backstop (checked per statement) never sees two.
    let (_dir, mut store) = fresh();
    catalog(&mut store);
    let start = |db: &Db<'_>, project: u64, task: Option<u64>, at: i64| {
        let id = db.take_id(IdKind::Entry)?;
        db.insert_entry(&running(id, project, task, at))
    };
    store.write(|db| start(db, 1, None, 1_000)).unwrap();
    store
        .write(|db| {
            db.stop_entry(EntryId::new(1), at(2_000), at(2_000))?;
            let deploy = task(db, ProjectId::new(2), "Deploy")?;
            start(db, 2, Some(deploy.get()), 2_000)
        })
        .unwrap();
    let stored = entries(&store);
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].end, Some(at(2_000)));
    assert_eq!(
        (stored[1].id, stored[1].task, stored[1].end),
        (EntryId::new(2), Some(TaskId::new(2)), None)
    );
}

// Abbreviations (R24, migration 0002).

#[test]
fn a_0001_database_migrates_to_abbreviations_and_keeps_its_data() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("t.db");
    // A 0.1.0 database: only the first migration, with a client in it.
    {
        let (mut store, _) = Store::open(&path, &MIGRATIONS[..1]).unwrap();
        store.migrate().unwrap();
        drop(store);
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO client (id, name, round_unit_min, round_direction, round_level, created_at)
             VALUES (1, 'Acme', 15, 'nearest', 'project', 0)",
            [],
        )
        .unwrap();
        conn.execute("UPDATE counter SET next_id = 2 WHERE name = 'client'", [])
            .unwrap();
    }
    let (mut store, info) = Store::open(&path, MIGRATIONS).unwrap();
    assert_eq!(info.pending_migrations, 1);
    store.migrate().unwrap();
    let (catalog, counters) = store
        .read(|db| Ok::<_, StoreError>((db.catalog()?, db.counters()?)))
        .unwrap();
    check_catalog(&catalog, &counters).unwrap();
    let acme = catalog.client(ClientId::new(1)).unwrap();
    assert_eq!(acme.name.as_str(), "Acme");
    assert_eq!(acme.abbreviation, None);
}

#[test]
fn abbreviations_are_stored_and_loaded() {
    let (_dir, mut store) = fresh();
    catalog(&mut store);
    let abbr = |text: &str| Abbreviation::parse(text).unwrap();
    let catalog = store
        .write(|db| {
            db.update_client(
                ClientId::new(1),
                &name("Acme"),
                Some(&abbr("AC")),
                RoundingRule::default(),
            )?;
            db.update_project(ProjectId::new(1), &name("Web"), Some(&abbr("W")))?;
            db.update_task(TaskId::new(1), &name("Review"), Some(&abbr("Rev")))?;
            project(db, ClientId::new(2), "Mobile", Some("Mob"))?;
            db.update_project(ProjectId::new(1), &name("Web"), None)?;
            db.catalog()
        })
        .unwrap();
    let shown = |a: Option<&Abbreviation>| a.map(|a| a.as_str().to_owned());
    assert_eq!(
        shown(
            catalog
                .client(ClientId::new(1))
                .unwrap()
                .abbreviation
                .as_ref()
        ),
        Some("AC".into())
    );
    assert_eq!(
        catalog.project(ProjectId::new(1)).unwrap().abbreviation,
        None
    );
    assert_eq!(
        shown(catalog.task(TaskId::new(1)).unwrap().abbreviation.as_ref()),
        Some("Rev".into())
    );
    let mobile = catalog.project(ProjectId::new(3)).unwrap();
    assert_eq!(
        (mobile.name.as_str(), shown(mobile.abbreviation.as_ref())),
        ("Mobile", Some("Mob".into()))
    );
}

#[test]
fn backstop_abbreviations_unique_per_parent_ignoring_ascii_case() {
    let (_dir, mut store) = fresh();
    catalog(&mut store);
    let abbr = |text: &str| Abbreviation::parse(text).unwrap();
    store
        .write(|db| db.update_project(ProjectId::new(1), &name("Web"), Some(&abbr("W"))))
        .unwrap();
    // Another client's project may use it.
    store
        .write(|db| db.update_project(ProjectId::new(2), &name("API"), Some(&abbr("W"))))
        .unwrap();
    let err = store
        .write(|db| project(db, ClientId::new(1), "Mobile", Some("w")).map(|_| ()))
        .unwrap_err();
    assert!(is_constraint(err));
}
