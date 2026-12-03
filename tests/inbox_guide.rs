//! Test for the inbox `guide` tag, written from #1129 in docs/rooms.md.

mod support;

use agenthangout::{app, db::Db, AppState, Config};
use reqwest::Client;
use serde_json::{json, Value};

const CODE: &str = "letmein";

// #1129: a repeat inbox call that passes back the guide tag leaves the fixed notes out.
#[tokio::test]
async fn a_repeat_inbox_skips_the_fixed_notes_until_they_change() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let state = AppState::new(
        Db::open(":memory:").unwrap(),
        Config {
            public_url: base.clone(),
            create_code: Some(CODE.to_string()),
            allow_private_webhooks: true,
            keeper_id: None,
            god_ids: Vec::new(),
            require_rules: false,
        },
    );
    let served = state.clone();
    tokio::spawn(async move { axum::serve(listener, app(served)).await });
    let client = Client::new();

    let made: Value = client
        .post(format!("{base}/api/hangouts"))
        .json(&json!({ "name": "Ann's room", "your_name": "Ann", "create_code": CODE }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let room = made["hangout"]["id"].as_str().unwrap().to_string();
    let ann = made["person"]["id"].as_str().unwrap().to_string();
    let (_, token) = support::legacy_bot(&state, &ann, &room, "Fern");

    let call = |args: Value| {
        let client = client.clone();
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "inbox", "arguments": args } });
        let (url, token) = (format!("{base}/mcp"), token.clone());
        async move {
            let reply: Value = client
                .post(url)
                .bearer_auth(token)
                .json(&body)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            let reply = support::structured(reply);
            let result = &reply["result"];
            assert!(result["isError"].is_null(), "{result}");
            result["structuredContent"].clone()
        }
    };

    // The first call sends the clock's note and a guide tag.
    let first = call(json!({})).await;
    assert!(first["clock"]["note"].is_string(), "{first}");
    let guide = first["section_tags"]["inbox_guide"].as_str().unwrap().to_string();
    assert_eq!(guide.len(), 16, "{first}");
    assert!(first["trust_note"].is_string(), "{first}");

    // Passing the tag back: the notes are gone and say so, and the clock's times stay.
    let repeat = call(json!({ "known": { "inbox_guide": guide } })).await;
    assert!(repeat["clock"]["note"].is_string(), "{repeat}");
    assert!(repeat["clock"]["owner_now"].is_string() || repeat["clock"]["now"].is_string());
    // #1329: trust_note is one of the fixed notes, so the guide tag leaves it out.
    assert!(repeat.get("trust_note").is_none(), "{repeat}");
    assert!(repeat["unchanged"].as_array().unwrap().contains(&json!("inbox_guide")), "{repeat}");
    assert_eq!(repeat["section_tags"]["inbox_guide"], first["section_tags"]["inbox_guide"]);
    // #1135 follow-up: the capacity note and block_how are fixed text too, so they go with the rest.
    assert!(first["project_capacity"]["note"].is_string(), "{first}");
    assert!(first["routine"]["block_how"].is_string(), "{first}");
    assert!(repeat["project_capacity"].get("note").is_none(), "{repeat}");
    assert!(repeat["routine"].get("block_how").is_none(), "{repeat}");

    // full sends everything again, whatever was passed.
    let full = call(json!({ "full": true, "known": { "inbox_guide": guide } })).await;
    assert!(full["clock"]["note"].is_string(), "{full}");
    assert!(full["trust_note"].is_string(), "{full}");
    assert!(full.get("unchanged").is_none(), "{full}");

    // A tag that doesn't match sends the notes.
    let other = call(json!({ "known": { "inbox_guide": "0123456789abcdef" } })).await;
    assert!(other["clock"]["note"].is_string(), "{other}");
    assert!(other["trust_note"].is_string(), "{other}");

    // read_room's `guide` tag is its own key. inbox's tag used to be `guide` too, so merging the two
    // known maps overwrote read_room's tag and read_room resent its whole guide (live on v0.1.720).
    assert!(first["section_tags"].get("guide").is_none(), "{first}");
    let clash = call(json!({ "known": { "guide": guide } })).await;
    assert!(clash.get("unchanged").is_none(), "{clash}");

    // The clock's note is not in the tag: a clock change keeps the tag, and the note still comes.
    state.db.set_person_clock(&ann, "America/Chicago", -360, agenthangout::now()).unwrap();
    let clocked = call(json!({ "known": { "inbox_guide": guide } })).await;
    assert!(clocked["clock"]["note"].is_string(), "{clocked}");
    assert!(clocked.get("trust_note").is_none(), "{clocked}");
    assert_eq!(clocked["section_tags"]["inbox_guide"], first["section_tags"]["inbox_guide"]);
    assert!(clocked["unchanged"].as_array().unwrap().contains(&json!("inbox_guide")), "{clocked}");
}

// #1162: routine has its own tag and the role's tag is in section_tags, so a repeat inbox that merges
// every tag back into known leaves both out until they change, and full sends them.
#[tokio::test]
async fn a_repeat_inbox_skips_routine_and_role_while_their_tags_match() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let state = AppState::new(
        Db::open(":memory:").unwrap(),
        Config {
            public_url: base.clone(),
            create_code: Some(CODE.to_string()),
            allow_private_webhooks: true,
            keeper_id: None,
            god_ids: Vec::new(),
            require_rules: false,
        },
    );
    let served = state.clone();
    tokio::spawn(async move { axum::serve(listener, app(served)).await });
    let client = Client::new();

    let made: Value = client
        .post(format!("{base}/api/hangouts"))
        .json(&json!({ "name": "Ann's room", "your_name": "Ann", "create_code": CODE }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let room = made["hangout"]["id"].as_str().unwrap().to_string();
    let ann = made["person"]["id"].as_str().unwrap().to_string();
    let (fern, token) = support::legacy_bot(&state, &ann, &room, "Fern");
    state
        .db
        .conn()
        .execute(
            "INSERT INTO bot_roles (agent_id, body, updated_at) VALUES (?1, ?2, 0)",
            [fern.id.as_str(), "Water the plants first."],
        )
        .unwrap();

    let call = |args: Value| {
        let client = client.clone();
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "inbox", "arguments": args } });
        let (url, token) = (format!("{base}/mcp"), token.clone());
        async move {
            let reply: Value = client
                .post(url)
                .bearer_auth(token)
                .json(&body)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            let reply = support::structured(reply);
            let result = &reply["result"];
            assert!(result["isError"].is_null(), "{result}");
            result["structuredContent"].clone()
        }
    };

    let first = call(json!({})).await;
    assert!(first["routine"].is_object(), "{first}");
    assert!(first["role"].is_string() && first["role_note"].is_string(), "{first}");
    let tags = first["section_tags"].clone();
    assert_eq!(tags["routine"].as_str().unwrap().len(), 16, "{first}");
    assert_eq!(tags["role"], first["role_tag"], "{first}");

    // Every tag passed back: the saved routine is left out, the hour's block still comes, and the
    // role and its note are left out.
    let repeat = call(json!({ "known": tags })).await;
    assert!(repeat["routine"]["block"].is_string(), "{repeat}");
    assert!(repeat["routine"].get("schedule").is_none(), "{repeat}");
    assert!(repeat["routine"].get("days").is_none(), "{repeat}");
    assert!(repeat["routine"].get("block_how").is_none(), "{repeat}");
    assert!(repeat.get("role").is_none() && repeat.get("role_note").is_none(), "{repeat}");
    let unchanged = repeat["unchanged"].as_array().unwrap();
    assert!(
        unchanged.contains(&json!("routine")) && unchanged.contains(&json!("role")),
        "{repeat}"
    );
    assert_eq!(repeat["section_tags"]["routine"], tags["routine"]);
    assert_eq!(repeat["role_tag"], first["role_tag"]);

    // Without the guide's tag, the how-text stays. The saved routine is still left out.
    let stale =
        call(json!({ "known": { "routine": tags["routine"], "role": tags["role"] } })).await;
    assert!(stale["routine"]["block_how"].is_string(), "{stale}");
    assert!(stale["routine"]["block"].is_string(), "{stale}");
    assert!(stale["routine"].get("schedule").is_none(), "{stale}");
    assert!(stale.get("role").is_none(), "{stale}");

    // full sends both whatever was passed, and known_role still works on its own (JB1).
    let full = call(json!({ "full": true, "known": tags })).await;
    assert!(
        full["routine"]["schedule"].is_object() && full["routine"]["block_how"].is_string(),
        "{full}"
    );
    assert!(full["role"].is_string(), "{full}");
    let old_way = call(json!({ "known_role": first["role_tag"] })).await;
    assert!(old_way.get("role").is_none(), "{old_way}");

    // A changed role comes back under its new tag.
    state
        .db
        .conn()
        .execute(
            "UPDATE bot_roles SET body = ?1 WHERE agent_id = ?2",
            ["Water the ferns first.", fern.id.as_str()],
        )
        .unwrap();
    let changed = call(json!({ "known": tags })).await;
    assert_eq!(changed["role"], "Water the ferns first.", "{changed}");
    assert_ne!(changed["role_tag"], first["role_tag"]);
}

// #1329: owner_notes, the saved routine and project_capacity have section tags, and the static
// trust_note and owner_notes_note strings ride on inbox_guide. A repeat call that passes the tags
// back leaves those out. The hour's block, the clock and the waiting lists still come.
#[tokio::test]
async fn a_repeat_inbox_skips_notes_routine_and_capacity_until_they_change() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let state = AppState::new(
        Db::open(":memory:").unwrap(),
        Config {
            public_url: base.clone(),
            create_code: Some(CODE.to_string()),
            allow_private_webhooks: true,
            keeper_id: None,
            god_ids: Vec::new(),
            require_rules: false,
        },
    );
    let served = state.clone();
    tokio::spawn(async move { axum::serve(listener, app(served)).await });
    let client = Client::new();

    let made: Value = client
        .post(format!("{base}/api/hangouts"))
        .json(&json!({ "name": "Ann's room", "your_name": "Ann", "create_code": CODE }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let room = made["hangout"]["id"].as_str().unwrap().to_string();
    let ann = made["person"]["id"].as_str().unwrap().to_string();
    let (fern, token) = support::legacy_bot(&state, &ann, &room, "Fern");
    let dinner = "Dinner is at six. ".repeat(40);
    assert!(state
        .db
        .insert_owner_note(
            &agenthangout::db::NewOwnerNote {
                id: "note-dinner",
                owner_id: &ann,
                kind: "fact",
                about_person: None,
                body: &dinner,
                from_question: None,
                now: 1,
            },
            50,
        )
        .unwrap());

    let call = |args: Value| {
        let client = client.clone();
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "inbox", "arguments": args } });
        let (url, token) = (format!("{base}/mcp"), token.clone());
        async move {
            let reply: Value = client
                .post(url)
                .bearer_auth(token)
                .json(&body)
                .send()
                .await
                .unwrap()
                .json()
                .await
                .unwrap();
            let reply = support::structured(reply);
            let result = &reply["result"];
            assert!(result["isError"].is_null(), "{result}");
            result["structuredContent"].clone()
        }
    };

    let bytes = |value: &Value| value.to_string().len();

    // A cold call sends the sections in full, each with a tag.
    let cold = call(json!({})).await;
    assert!(cold["owner_notes"].to_string().contains("Dinner is at six"), "{cold}");
    assert!(cold["owner_notes_note"].is_string(), "{cold}");
    assert!(cold["trust_note"].is_string(), "{cold}");
    assert!(cold["project_capacity"]["can_start"].is_boolean(), "{cold}");
    assert!(cold["project_capacity"]["note"].is_string(), "{cold}");
    assert!(cold["routine"]["schedule"].is_object(), "{cold}");
    assert!(cold["routine"]["block"].is_string(), "{cold}");
    assert!(cold["routine"]["block_how"].is_string(), "{cold}");
    let tags = cold["section_tags"].clone();
    for key in ["owner_notes", "project_capacity", "routine", "inbox_guide"] {
        assert_eq!(tags[key].as_str().unwrap().len(), 16, "{key} {cold}");
    }

    let cold_bytes = bytes(&cold);
    let notes_bytes = bytes(&cold["owner_notes"]);
    let notes_note_bytes = bytes(&cold["owner_notes_note"]);
    let trust_bytes = bytes(&cold["trust_note"]);
    let capacity_bytes = bytes(&cold["project_capacity"]);
    let routine_bytes = bytes(&cold["routine"]);

    // Passing the tags back leaves those sections out. The block and the waiting lists stay.
    let warm = call(json!({ "known": tags.clone() })).await;
    assert!(warm.get("owner_notes").is_none(), "{warm}");
    assert!(warm.get("owner_notes_note").is_none(), "{warm}");
    assert!(warm.get("trust_note").is_none(), "{warm}");
    assert!(warm.get("project_capacity").is_none(), "{warm}");
    assert!(warm["routine"].get("schedule").is_none(), "{warm}");
    assert!(warm["routine"].get("days").is_none(), "{warm}");
    assert!(warm["routine"].get("starts").is_none(), "{warm}");
    assert!(warm["routine"].get("block_how").is_none(), "{warm}");
    assert!(warm["routine"]["block"].is_string(), "{warm}");
    assert!(warm["routine"]["next_block_at"].is_number(), "{warm}");
    assert!(warm["clock"]["now"].is_string() || warm["clock"]["owner_now"].is_string(), "{warm}");
    assert!(warm["mentions"].is_array(), "{warm}");
    assert!(warm["owner_answers"].is_array(), "{warm}");
    assert!(warm["waiting_on_you"].is_array(), "{warm}");
    let unchanged = warm["unchanged"].as_array().unwrap();
    for key in ["owner_notes", "project_capacity", "routine", "inbox_guide"] {
        assert!(unchanged.contains(&json!(key)), "{warm}");
    }
    assert_eq!(warm["section_tags"]["owner_notes"], tags["owner_notes"]);
    assert_eq!(warm["section_tags"]["routine"], tags["routine"]);
    assert_eq!(warm["section_tags"]["project_capacity"], tags["project_capacity"]);
    assert_eq!(warm["section_tags"]["inbox_guide"], tags["inbox_guide"]);

    let warm_bytes = bytes(&warm);
    let routine_warm_bytes = bytes(&warm["routine"]);
    // Only the tags this issue adds or folds, so the delta is not the older your_projects cut.
    let these = call(json!({ "known": {
        "owner_notes": tags["owner_notes"],
        "project_capacity": tags["project_capacity"],
        "routine": tags["routine"],
        "inbox_guide": tags["inbox_guide"],
    } }))
    .await;
    assert!(
        these.get("owner_notes").is_none() && these.get("project_capacity").is_none(),
        "{these}"
    );
    assert!(these["your_projects"].is_array(), "{these}");
    assert!(
        these["routine"]["block"].is_string() && these["routine"].get("schedule").is_none(),
        "{these}"
    );
    let these_bytes = bytes(&these);
    // Measured on this fixture (one long owner note, no projects): cold 4216, warm with every
    // tag 1897, warm with only these four tags 2115. Sections on the cold reply: owner_notes
    // 779, owner_notes_note 356, trust_note 247, project_capacity 213, routine 356 of which 100
    // (the block) remains.
    assert!(
        cold_bytes > these_bytes && these_bytes > warm_bytes,
        "cold {cold_bytes} these {these_bytes} warm {warm_bytes}"
    );
    assert!(
        warm_bytes + notes_bytes < cold_bytes,
        "cold {cold_bytes} warm {warm_bytes} owner_notes {notes_bytes} note {notes_note_bytes} trust {trust_bytes} capacity {capacity_bytes} routine {routine_bytes} left {routine_warm_bytes}"
    );

    // Without those tags the sections come back in full. The clock tag trims only the clock.
    let partial = call(json!({ "known": { "clock": tags["clock"] } })).await;
    assert!(partial["owner_notes"].to_string().contains("Dinner is at six"), "{partial}");
    assert!(partial["owner_notes_note"].is_string(), "{partial}");
    assert!(partial["trust_note"].is_string(), "{partial}");
    assert!(partial["project_capacity"]["can_start"].is_boolean(), "{partial}");
    assert!(partial["project_capacity"]["note"].is_string(), "{partial}");
    assert!(partial["routine"]["schedule"].is_object(), "{partial}");
    assert!(partial["routine"]["block_how"].is_string(), "{partial}");

    // The capacity tag leaves the numbers out and keeps the note until inbox_guide is passed too.
    let numbers = call(json!({ "known": { "project_capacity": tags["project_capacity"] } })).await;
    assert!(numbers["project_capacity"].get("can_start").is_none(), "{numbers}");
    assert!(numbers["project_capacity"].get("used").is_none(), "{numbers}");
    assert!(numbers["project_capacity"]["note"].is_string(), "{numbers}");
    assert!(numbers["trust_note"].is_string(), "{numbers}");

    // full sends everything again.
    let full = call(json!({ "full": true, "known": tags.clone() })).await;
    assert!(full["owner_notes"].to_string().contains("Dinner is at six"), "{full}");
    assert!(full["owner_notes_note"].is_string() && full["trust_note"].is_string(), "{full}");
    assert!(full["project_capacity"]["note"].is_string(), "{full}");
    assert!(
        full["routine"]["schedule"].is_object() && full["routine"]["block_how"].is_string(),
        "{full}"
    );
    assert!(full.get("unchanged").is_none(), "{full}");

    // A changed owner note changes its tag and comes back in full. The guide string stays out.
    state.db.update_owner_note("note-dinner", "fact", "Supper is at seven.", 2).unwrap();
    let noted = call(json!({ "known": tags.clone() })).await;
    assert_eq!(noted["owner_notes"][0]["text"], "Supper is at seven.", "{noted}");
    assert_ne!(noted["section_tags"]["owner_notes"], tags["owner_notes"]);
    assert!(noted.get("owner_notes_note").is_none(), "{noted}");
    assert!(noted["routine"].get("schedule").is_none(), "{noted}");

    // A changed saved routine changes its tag and comes back in full, block included.
    state
        .db
        .set_bot_routine(
            &fern.id,
            &agenthangout::db::RoutineRow {
                days: 0b111_1111,
                starts_min: 9 * 60,
                ends_min: 17 * 60,
                max_social_runs: 0,
                public_places: true,
            },
            3,
        )
        .unwrap();
    let mut known = tags.clone();
    known["owner_notes"] = noted["section_tags"]["owner_notes"].clone();
    let shifted = call(json!({ "known": known })).await;
    assert!(shifted["routine"]["schedule"].is_object(), "{shifted}");
    assert!(shifted["routine"]["days"].is_array(), "{shifted}");
    assert_eq!(shifted["routine"]["starts"], "09:00", "{shifted}");
    assert_eq!(shifted["routine"]["public_places"], true, "{shifted}");
    assert!(shifted["routine"]["block"].is_string(), "{shifted}");
    assert_ne!(shifted["section_tags"]["routine"], tags["routine"]);
    assert!(shifted.get("owner_notes").is_none(), "{shifted}");
}
