//! The read models that need no stored data: day bounds across DST and a hand-built catalog
//! with archived items (plan.md step 4). The read models over stored data are tested in
//! tt-app's `tests/read_models.rs`, on an in-memory database (changes/2026-12-02-simplify-core).

use jiff::civil;
use tt_core::read::{self, day_bounds, local_date};
use tt_core::testing::{at, berlin};
use tt_core::{
    Catalog, ClientId, Combo, Counters, Instant, Name, ProjectId, RoundingRule, Settings, TaskId,
    check_catalog,
};

const ACME: ClientId = ClientId::new(1);
const BETA: ClientId = ClientId::new(2);
const WEB: ProjectId = ProjectId::new(1);
const API: ProjectId = ProjectId::new(2);

fn t(local: &str) -> Instant {
    at(&berlin(), local)
}

fn date(s: &str) -> civil::Date {
    s.parse().unwrap()
}

#[test]
fn day_bounds_follow_dst() {
    let tz = berlin();
    let len = |d: &str| {
        let (from, to) = day_bounds(date(d), &tz).unwrap();
        to.seconds_since(from)
    };
    assert_eq!(len("2026-10-17"), 24 * 3600);
    assert_eq!(len("2026-03-29"), 23 * 3600);
    assert_eq!(len("2026-10-25"), 25 * 3600);
    assert_eq!(
        local_date(t("2026-10-17T23:59:59"), &tz),
        date("2026-10-17")
    );
}

#[test]
fn archived_items_are_not_offered() {
    // An archived client (no command yet) or task hides its combos, like an archived project.
    let now = t("2026-10-17T08:00");
    let name = |s: &str| Name::parse(s).unwrap();
    let catalog = Catalog::from_parts(
        [
            tt_core::Client {
                id: ACME,
                name: name("Acme"),
                abbreviation: None,
                rule: RoundingRule::default(),
                archived_at: None,
                created_at: now,
            },
            tt_core::Client {
                id: BETA,
                name: name("Beta"),
                abbreviation: None,
                rule: RoundingRule::default(),
                archived_at: Some(now),
                created_at: now,
            },
        ],
        [
            tt_core::Project {
                id: WEB,
                client: ACME,
                name: name("Web"),
                abbreviation: None,
                archived_at: None,
                created_at: now,
            },
            tt_core::Project {
                id: API,
                client: BETA,
                name: name("API"),
                abbreviation: None,
                archived_at: None,
                created_at: now,
            },
        ],
        [tt_core::Task {
            id: TaskId::new(1),
            project: WEB,
            name: name("Review"),
            abbreviation: None,
            archived_at: Some(now),
            created_at: now,
        }],
        Settings::default(),
    );
    let counters = Counters {
        next_client: 3,
        next_project: 3,
        next_task: 2,
        next_entry: 1,
    };
    check_catalog(&catalog, &counters).unwrap();
    let all: Vec<_> = read::quick_switch(&catalog, &[], "e")
        .into_iter()
        .map(|r| r.label)
        .collect();
    assert_eq!(all, ["Acme / Web"]);
    let blank: Vec<_> = read::quick_switch(&catalog, &[], "")
        .into_iter()
        .map(|r| r.label)
        .collect();
    assert_eq!(blank, ["Acme / Web"]);
    let on_api = [Combo {
        project: API,
        task: None,
    }];
    assert!(read::recents(&catalog, &on_api, 8).is_empty());
    assert!(read::task_matches(&catalog, WEB, "rev").tasks.is_empty());
    // An archived name still counts, so it isn't offered for creation (OQ-7).
    assert_eq!(
        read::task_matches(&catalog, WEB, "Review").offer_create,
        None
    );
}
