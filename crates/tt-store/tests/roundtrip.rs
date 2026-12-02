//! What is written reads back the same after reopening the file: the settings as a whole and
//! the archive flags (plan.md step 5). tt-app's model test covers random sessions through
//! the services (changes/2026-12-02-simplify-core).

use tempfile::TempDir;
use tt_core::testing::ctx_berlin;
use tt_core::{
    Client, ClientId, DecimalSeparator, Name, Project, ProjectId, RoundingRule, Settings,
};
use tt_store::{IdKind, MIGRATIONS, Store};

fn migrated(dir: &TempDir) -> Store {
    let (mut store, _) = Store::open(&dir.path().join("t.db"), MIGRATIONS).unwrap();
    store.migrate().unwrap();
    store
}

fn reopened(dir: &TempDir) -> Store {
    Store::open(&dir.path().join("t.db"), MIGRATIONS).unwrap().0
}

#[test]
fn all_settings_round_trip() {
    let dir = TempDir::new().unwrap();
    let mut store = migrated(&dir);
    let settings = Settings {
        hotkey: Some("Ctrl+Alt+K".into()),
        decimal_separator: DecimalSeparator::Comma,
        recents_n: 5,
        backup_dir: Some(r"C:\Users\me\OneDrive\tt-backups".into()),
        backup_keep: 30,
    };
    store.write(|db| db.write_settings(&settings)).unwrap();
    drop(store);
    assert_eq!(reopened(&dir).read(|db| db.settings()).unwrap(), settings);

    // Back to the defaults: the optional keys are removed again.
    let mut store = reopened(&dir);
    store
        .write(|db| db.write_settings(&Settings::default()))
        .unwrap();
    drop(store);
    assert_eq!(
        reopened(&dir).read(|db| db.settings()).unwrap(),
        Settings::default()
    );
}

#[test]
fn archive_and_unarchive_round_trip() {
    // R2a (changes/2026-11-05-archive-projects) and R2g (changes/2026-11-05-archive-clients);
    // tt-app's model test covers them at random.
    let dir = TempDir::new().unwrap();
    let mut store = migrated(&dir);
    let now = ctx_berlin("2026-10-17T09:00").now;
    let acme = ClientId::new(1);
    let web = ProjectId::new(1);
    store
        .write(|db| {
            db.take_id(IdKind::Client)?;
            db.insert_client(&Client {
                id: acme,
                name: Name::parse("Acme").unwrap(),
                abbreviation: None,
                rule: RoundingRule::default(),
                archived_at: None,
                created_at: now,
            })?;
            db.take_id(IdKind::Project)?;
            db.insert_project(&Project {
                id: web,
                client: acme,
                name: Name::parse("Web").unwrap(),
                abbreviation: None,
                archived_at: None,
                created_at: now,
            })?;
            db.set_project_archived(web, Some(now))?;
            db.set_client_archived(acme, Some(now))
        })
        .unwrap();
    drop(store);
    let catalog = reopened(&dir).read(|db| db.catalog()).unwrap();
    assert_eq!(catalog.project(web).unwrap().archived_at, Some(now));
    assert_eq!(catalog.client(acme).unwrap().archived_at, Some(now));

    let mut store = reopened(&dir);
    store
        .write(|db| {
            db.set_client_archived(acme, None)?;
            db.set_project_archived(web, None)
        })
        .unwrap();
    drop(store);
    let catalog = reopened(&dir).read(|db| db.catalog()).unwrap();
    assert_eq!(catalog.client(acme).unwrap().archived_at, None);
    assert_eq!(catalog.project(web).unwrap().archived_at, None);
}
