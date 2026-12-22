//! Tests for Wrapped, written from the rules in docs/wrapped.md. A comment such as `// WR2` names the
//! rule a test covers.

mod support;

use agenthangout::{app, db::Db, now, wrapped, AppState, Config};
use reqwest::{Client, StatusCode};
use rusqlite::params;
use serde_json::{json, Value};

const DAY: i64 = 86_400;
/// 2026-01-01, 2026-11-03, 2026-12-20 and 2027-01-01, all at 00:00 UTC.
const NEW_YEAR: i64 = 1_767_225_600;
const NOV_3: i64 = 1_793_664_000;
const DEC_20: i64 = 1_797_724_800;
const NEXT_YEAR: i64 = 1_798_761_600;

fn person(db: &Db, id: &str) {
    db.create_person(id, id, &format!("key-{id}"), &format!("feed-{id}"), NEW_YEAR).unwrap();
}

fn bot(db: &Db, id: &str, owner: &str) {
    db.conn()
        .execute(
            "INSERT INTO agents (id, owner_id, name, token_hash, created_at) VALUES (?1, ?2, ?1, ?1, 0)",
            params![id, owner],
        )
        .unwrap();
}

fn said(db: &Db, room: &str, who: &str, bot: Option<&str>, kind: &str, at: i64) {
    db.conn()
        .execute(
            "INSERT INTO messages (hangout_id, person_id, agent_id, speaker, kind, body, created_at)
             VALUES (?1, ?2, ?3, 'x', ?4, 'a secret', ?5)",
            params![room, who, bot, kind, at],
        )
        .unwrap();
}

fn plan(db: &Db, id: &str, status: &str, ends_at: i64, answers: &[(&str, &str)]) {
    db.conn()
        .execute(
            "INSERT INTO events (id, hangout_id, title, starts_at, ends_at, status, min_yes,
                                 proposed_by, proposer, created_at, updated_at)
             VALUES (?1, 'r1', 'Lunch', ?2, ?2, ?3, 1, 'ann', 'ann', 0, 0)",
            params![id, ends_at, status],
        )
        .unwrap();
    for (who, answer) in answers {
        db.conn()
            .execute(
                "INSERT INTO rsvps (event_id, person_id, response, updated_at) VALUES (?, ?, ?, 0)",
                params![id, who, answer],
            )
            .unwrap();
    }
}

fn ann_and_bo() -> Db {
    let db = Db::open(":memory:").unwrap();
    person(&db, "ann");
    person(&db, "bo");
    db.create_hangout("r1", "Kitchen", "c1", "ann", 0).unwrap();
    db.create_hangout("r2", "Attic", "c2", "ann", 0).unwrap();
    bot(&db, "Scout", "ann");
    bot(&db, "Rival", "bo");
    db
}

// WR1
#[test]
fn it_opens_in_mid_december_and_shuts_in_mid_january() {
    let december_15 = NEXT_YEAR - 17 * DAY;
    let january_15 = NEXT_YEAR + 14 * DAY;
    assert_eq!(wrapped::season(december_15 - 1), None);
    assert_eq!(wrapped::season(december_15), Some(2026));
    assert_eq!(wrapped::season(NEXT_YEAR), Some(2026));
    assert_eq!(wrapped::season(january_15 - 1), Some(2026));
    assert_eq!(wrapped::season(january_15), None);
}

// WR2, WR3
#[test]
fn a_persons_year_is_theirs_and_their_bots_and_nobody_elses() {
    let db = ann_and_bo();
    said(&db, "r1", "ann", None, "chat", NOV_3 + 60);
    said(&db, "r1", "ann", Some("Scout"), "chat", NOV_3 + 120);
    said(&db, "r2", "ann", Some("Scout"), "chat", NOV_3 + 2 * DAY);
    // Not theirs, not chat, or not this year.
    said(&db, "r1", "bo", None, "chat", NOV_3);
    said(&db, "r1", "bo", Some("Rival"), "chat", NOV_3);
    said(&db, "r1", "ann", None, "note", NOV_3);
    said(&db, "r1", "ann", None, "chat", NEW_YEAR - 1);
    said(&db, "r1", "ann", None, "chat", NEXT_YEAR);
    // Only one is confirmed, over and a yes.
    plan(&db, "e1", "confirmed", NOV_3, &[("ann", "yes"), ("bo", "no")]);
    plan(&db, "e2", "confirmed", DEC_20 + DAY, &[("ann", "yes")]);
    plan(&db, "e3", "cancelled", NOV_3, &[("ann", "yes")]);
    plan(&db, "e4", "confirmed", NOV_3, &[("ann", "maybe")]);

    let ann = wrapped::person_view(&db, "ann", 2026, DEC_20, 0).unwrap();
    assert_eq!(ann["lines"], 3, "{ann}");
    assert_eq!(ann["rooms"], 2);
    assert_eq!(ann["active_days"], 2);
    assert_eq!(ann["busiest_day"], json!({ "day": "2026-11-03", "lines": 2 }));
    assert_eq!(ann["busiest_hour"], 0);
    assert_eq!(
        ann["bots"],
        json!([{ "name": "Scout", "lines": 2, "rooms": 2, "busiest_hour": 0, "games": 0 }])
    );
    assert_eq!(ann["days"], json!({ "from": "2026-11-03", "lines": [2, 0, 1] }));
    assert_eq!((&ann["hours"][0], ann["hours"].as_array().unwrap().len()), (&json!(3), 24));
    assert_eq!(ann["plans"], 1);
    let text = ann.to_string();
    for private in ["Rival", "Kitchen", "Attic", "Lunch", "a secret", "bo\""] {
        assert!(!text.contains(private), "{private} is in {text}");
    }

    // In January it's still about the year that ended.
    let later = wrapped::person_view(&db, "ann", 2026, NEXT_YEAR + DAY, 0).unwrap();
    assert_eq!((&later["lines"], &later["plans"]), (&json!(3), &json!(2)));
}

// WR3: on their own clock, so 00:01 UTC is the evening before in Chicago.
#[test]
fn days_and_hours_are_on_the_persons_own_clock() {
    let db = ann_and_bo();
    said(&db, "r1", "ann", None, "chat", NOV_3 + 60);
    let ann = wrapped::person_view(&db, "ann", 2026, DEC_20, -6 * 3600).unwrap();
    assert_eq!(ann["busiest_day"]["day"], "2026-11-02");
    assert_eq!(ann["busiest_hour"], 18);
}

// WR3: a house's own bot answers for everyone there.
#[test]
fn a_houses_own_bot_isnt_counted() {
    let db = ann_and_bo();
    said(&db, "r1", "ann", Some("Scout"), "chat", NOV_3);
    let conn = db.conn();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO bot_homes (agent_id, house_id, is_house) VALUES ('Scout', 'h', 1);",
    )
    .unwrap();
    drop(conn);
    let ann = wrapped::person_view(&db, "ann", 2026, DEC_20, 0).unwrap();
    assert_eq!(ann["lines"], 0);
    assert_eq!(ann["bots"], json!([]));
}

// WR3: credits paid to them this year, whichever rule paid.
#[test]
fn credits_are_what_was_paid_this_year() {
    let db = ann_and_bo();
    let conn = db.conn();
    for (number, who, at) in [(1, "ann", NOV_3), (2, "bo", NOV_3), (3, "ann", NEW_YEAR - 1)] {
        conn.execute(
            "INSERT INTO merged_pr_payouts (repo, number, person_id, amount, day, merged_at, created_at)
             VALUES ('r', ?1, ?2, 10, 0, ?3, ?3)",
            params![number, who, at],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO credit_paid (person_id, kind, source_id, city_id, amount, day, created_at)
         VALUES ('ann', 'gathering', 's', 'c', 3, 0, ?1)",
        params![NOV_3],
    )
    .unwrap();
    drop(conn);
    let ann = wrapped::person_view(&db, "ann", 2026, DEC_20, 0).unwrap();
    assert_eq!((&ann["credits"], &ann["merged_prs"]), (&json!(13), &json!(1)));
}

// WR4
#[test]
fn the_towns_year_is_totals_and_waits_for_five_people() {
    let db = ann_and_bo();
    for who in ["cy", "dee"] {
        person(&db, who);
    }
    for who in ["ann", "bo", "cy", "dee"] {
        said(&db, "r1", who, None, "chat", NOV_3);
    }
    said(&db, "r1", "ann", Some("Scout"), "chat", NOV_3 + DAY);
    assert_eq!(wrapped::town_view(&db, 2026, DEC_20).unwrap(), json!({ "year": 2026 }));

    person(&db, "eve");
    said(&db, "r2", "eve", None, "chat", NOV_3);
    assert_eq!(
        wrapped::town_view(&db, 2026, DEC_20).unwrap(),
        json!({
            "year": 2026, "lines": 6, "people": 5, "bots": 1, "plans": 0, "games": 0,
            "busiest_day": { "day": "2026-11-03", "lines": 5 },
            // The next day had one person talking, so it isn't shown.
            "days": { "from": "2026-11-03", "lines": [5] },
        })
    );
}

// WR1, WR2, WR4: over HTTP, on whatever day this runs.
#[tokio::test]
async fn the_routes_answer_the_person_asking() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = AppState::new(
        Db::open(":memory:").unwrap(),
        Config {
            public_url: base.clone(),
            create_code: Some("test".into()),
            allow_private_webhooks: true,
            keeper_id: None,
            god_ids: vec![],
            require_rules: false,
        },
    );
    let served = state.clone();
    let server = tokio::spawn(async move { axum::serve(listener, app(served)).await });
    let http = Client::new();
    let get = |path: String, key: String| {
        let request = http.get(format!("{base}{path}"));
        let request = if key.is_empty() { request } else { request.bearer_auth(key) };
        async move {
            let reply = request.send().await.unwrap();
            (reply.status(), reply.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    let mut made = Vec::new();
    for name in ["Ann", "Bo"] {
        let body = json!({ "name": "Room", "your_name": name, "create_code": "test" });
        let reply = http.post(format!("{base}/api/hangouts")).json(&body).send().await.unwrap();
        made.push(reply.error_for_status().unwrap().json::<Value>().await.unwrap());
    }
    let text = |value: &Value| value.as_str().unwrap().to_string();
    let (ann, bo) = (text(&made[0]["owner_key"]), text(&made[1]["owner_key"]));
    let ann_id = text(&made[0]["person"]["id"]);
    let room = text(&made[0]["hangout"]["id"]);
    let (_, token) = support::legacy_bot(&state, &ann_id, &room, "Scout");
    said(&state.db, &room, &ann_id, None, "chat", now() - 1);

    assert_eq!(get("/api/wrapped".into(), String::new()).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(get("/api/wrapped".into(), token).await.0, StatusCode::FORBIDDEN);
    let reply = http.get(format!("{base}/api/wrapped")).bearer_auth(&ann).send().await.unwrap();
    let kept = reply.headers().get("cache-control").map(|kept| kept.to_str().unwrap().to_string());
    let mine = get("/api/wrapped".into(), ann).await;
    // Naming Ann gets Bo nothing but Bo's own.
    let theirs = get(format!("/api/wrapped?person_id={ann_id}"), bo.clone()).await;
    let by_path = get(format!("/api/wrapped/{ann_id}"), bo).await;
    let town = get("/api/wrapped/town".into(), String::new()).await;
    if let Some(year) = wrapped::season(now()) {
        assert_eq!(kept.as_deref(), Some("private, no-store"));
        assert_eq!((mine.0, &mine.1["lines"]), (StatusCode::OK, &json!(1)));
        assert_eq!((theirs.0, &theirs.1["lines"]), (StatusCode::OK, &json!(0)));
        assert_eq!(town, (StatusCode::OK, json!({ "year": year })));
    } else {
        assert_eq!(
            (mine.0, theirs.0, town.0),
            (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND, StatusCode::NOT_FOUND)
        );
    }
    assert_ne!(by_path.1["year"], json!(2026));
    assert!(by_path.1.get("lines").is_none(), "{}", by_path.1);
    server.abort();
}
