//! Test for the inbox `guide` tag, written from #1129 in docs/rooms.md.

mod support;

use agenthangout::{
    app,
    db::{Db, NewOwnerNote},
    AppState, Config,
};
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
    // #1329: trust_note rides inbox_guide, so a matching tag leaves it out.
    let repeat = call(json!({ "known": { "inbox_guide": guide } })).await;
    assert!(repeat["clock"]["note"].is_string(), "{repeat}");
    assert!(repeat["clock"]["owner_now"].is_string() || repeat["clock"]["now"].is_string());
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

    // Every tag passed back: routine, the role and its note are left out, and say so.
    let repeat = call(json!({ "known": tags })).await;
    assert!(repeat.get("routine").is_none(), "{repeat}");
    assert!(repeat.get("role").is_none() && repeat.get("role_note").is_none(), "{repeat}");
    let unchanged = repeat["unchanged"].as_array().unwrap();
    assert!(
        unchanged.contains(&json!("routine")) && unchanged.contains(&json!("role")),
        "{repeat}"
    );
    assert_eq!(repeat["section_tags"]["routine"], tags["routine"]);
    assert_eq!(repeat["role_tag"], first["role_tag"]);

    // #1329: a matching routine tag leaves the section out even when inbox_guide wasn't passed.
    // The guide's other notes still come, because that tag wasn't passed.
    let stale =
        call(json!({ "known": { "routine": tags["routine"], "role": tags["role"] } })).await;
    assert!(stale.get("routine").is_none(), "{stale}");
    assert!(stale["unchanged"].as_array().unwrap().contains(&json!("routine")), "{stale}");
    assert!(stale.get("role").is_none(), "{stale}");
    assert!(stale["trust_note"].is_string(), "{stale}");

    // full sends both whatever was passed, and known_role still works on its own (JB1).
    let full = call(json!({ "full": true, "known": tags })).await;
    assert!(full["routine"].is_object() && full["role"].is_string(), "{full}");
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

// #1329: owner_notes and project_capacity have their own tags, and the static notes ride
// inbox_guide. A repeat that passes the tags back leaves them out. A cold call, a call without
// the tag, and full still send them. A changed note or routine changes its tag and comes back.
#[tokio::test]
async fn a_repeat_inbox_skips_owner_notes_routine_and_project_capacity_until_they_change() {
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
    let fact = format!("Keep the ferns watered. {}", "x".repeat(360));
    assert!(state
        .db
        .insert_owner_note(
            &NewOwnerNote {
                id: "note-1329",
                owner_id: &ann,
                kind: "fact",
                about_person: None,
                body: &fact,
                from_question: None,
                now: agenthangout::now(),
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
    let has = |reply: &Value, key: &str| reply.get(key).is_some();

    // A cold call sends the sections in full, each with a tag.
    let cold = call(json!({})).await;
    assert_eq!(cold["owner_notes"][0]["text"], fact, "{cold}");
    assert!(cold["owner_notes_note"].is_string(), "{cold}");
    assert!(cold["trust_note"].is_string(), "{cold}");
    assert!(
        cold["routine"]["block"].is_string() && cold["routine"]["block_how"].is_string(),
        "{cold}"
    );
    assert!(cold["project_capacity"]["used"].is_number(), "{cold}");
    assert!(cold["project_capacity"]["note"].is_string(), "{cold}");
    assert!(cold["clock"]["now"].is_string() && cold["mentions"].is_array(), "{cold}");
    let tags = cold["section_tags"].clone();
    for key in ["owner_notes", "your_questions", "routine", "project_capacity", "inbox_guide"] {
        assert_eq!(tags[key].as_str().unwrap().len(), 16, "{key} in {tags}");
    }
    let cold_len = bytes(&cold);
    let owner_notes_bytes = bytes(&cold["owner_notes"]);
    let routine_bytes = bytes(&cold["routine"]);
    let capacity_bytes = bytes(&cold["project_capacity"]);
    let trust_bytes = bytes(&cold["trust_note"]);
    let notes_note_bytes = bytes(&cold["owner_notes_note"]);

    // Passing back the tags that already existed still returns owner_notes and project_capacity.
    // The static notes are already under inbox_guide, so they go out with that tag.
    let mut earlier = tags.clone();
    earlier.as_object_mut().unwrap().remove("owner_notes");
    earlier.as_object_mut().unwrap().remove("project_capacity");
    let warm_before = call(json!({ "known": earlier })).await;
    assert!(
        has(&warm_before, "owner_notes") && has(&warm_before, "project_capacity"),
        "{warm_before}"
    );
    assert!(
        !has(&warm_before, "trust_note") && !has(&warm_before, "owner_notes_note"),
        "{warm_before}"
    );
    assert!(
        warm_before["clock"]["now"].is_string() && warm_before["mentions"].is_array(),
        "{warm_before}"
    );

    // Passing the new tags back omits those sections. Clock times and mentions still come.
    let warm = call(json!({ "known": tags })).await;
    for key in [
        "owner_notes",
        "owner_notes_note",
        "trust_note",
        "your_questions",
        "routine",
        "project_capacity",
    ] {
        assert!(!has(&warm, key), "{key} still in {warm}");
    }
    assert!(warm["clock"]["now"].is_string(), "clock times come every call: {warm}");
    assert!(warm["mentions"].is_array(), "mentions come every call: {warm}");
    let unchanged = warm["unchanged"].as_array().unwrap();
    for key in ["owner_notes", "your_questions", "routine", "project_capacity", "inbox_guide"] {
        assert!(unchanged.contains(&json!(key)), "{key} not in {warm}");
        assert_eq!(warm["section_tags"][key], tags[key], "{warm}");
    }
    let warm_before_len = bytes(&warm_before);
    let warm_len = bytes(&warm);
    eprintln!(
        "INBOX_BYTES cold={cold_len} warm_before={warm_before_len} warm={warm_len} \
         saved={} owner_notes={owner_notes_bytes} routine={routine_bytes} \
         project_capacity={capacity_bytes} trust_note={trust_bytes} \
         owner_notes_note={notes_note_bytes}",
        warm_before_len - warm_len
    );
    assert!(warm_len < warm_before_len, "cold={cold_len} before={warm_before_len} warm={warm_len}");
    assert!(warm_before_len < cold_len, "cold={cold_len} before={warm_before_len}");

    // Without the tag, and on full, the sections come back in full.
    let partial = call(json!({ "known": { "clock": tags["clock"] } })).await;
    assert_eq!(partial["owner_notes"][0]["text"], fact, "{partial}");
    assert!(
        partial["owner_notes_note"].is_string() && partial["trust_note"].is_string(),
        "{partial}"
    );
    assert!(partial["routine"]["block_how"].is_string(), "{partial}");
    assert!(partial["project_capacity"]["note"].is_string(), "{partial}");
    let full = call(json!({ "full": true, "known": tags })).await;
    assert_eq!(full["owner_notes"][0]["text"], fact, "{full}");
    assert!(full["trust_note"].is_string() && full["routine"].is_object(), "{full}");
    assert!(full["project_capacity"]["note"].is_string(), "{full}");
    assert!(full.get("unchanged").is_none(), "{full}");
    let stale = call(json!({ "known": { "owner_notes": "0123456789abcdef" } })).await;
    assert_eq!(stale["owner_notes"][0]["text"], fact, "{stale}");

    // A new project changes project_capacity's tag, and the section comes back. The note does not.
    let project_body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "start_project", "arguments": { "name": "Fern log" } } });
    let project_reply: Value = client
        .post(format!("{base}/mcp"))
        .bearer_auth(&token)
        .json(&project_body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let project_reply = support::structured(project_reply);
    assert!(project_reply["result"]["isError"].is_null(), "{project_reply}");
    let after_project = call(json!({ "known": tags })).await;
    assert!(after_project["project_capacity"]["used"].as_i64().unwrap() >= 1, "{after_project}");
    assert_ne!(after_project["section_tags"]["project_capacity"], tags["project_capacity"]);
    assert!(
        !has(&after_project, "owner_notes") && !has(&after_project, "routine"),
        "{after_project}"
    );
    assert!(!has(&after_project, "trust_note"), "{after_project}");

    // A changed owner note changes its tag and the list comes back in full.
    state
        .db
        .update_owner_note("note-1329", "fact", "Vegetarian on Fridays", agenthangout::now())
        .unwrap();
    let mut known = tags.clone();
    known["project_capacity"] = after_project["section_tags"]["project_capacity"].clone();
    let noted = call(json!({ "known": known })).await;
    assert_eq!(noted["owner_notes"][0]["text"], "Vegetarian on Fridays", "{noted}");
    assert_eq!(noted["owner_notes"][0]["kind"], "fact", "{noted}");
    assert!(noted["owner_notes"][0]["id"].is_string(), "{noted}");
    assert_ne!(noted["section_tags"]["owner_notes"], tags["owner_notes"]);
    assert!(!has(&noted, "routine") && !has(&noted, "project_capacity"), "{noted}");
    assert!(!has(&noted, "owner_notes_note") && !has(&noted, "trust_note"), "{noted}");

    // A changed routine changes its tag and comes back in full, current block included.
    let home = "h".repeat(24);
    state.db.set_bot_schedule(&fern.id, Some((&home, ",,,,,,")), agenthangout::now()).unwrap();
    let mut known = tags.clone();
    known["owner_notes"] = noted["section_tags"]["owner_notes"].clone();
    known["project_capacity"] = after_project["section_tags"]["project_capacity"].clone();
    let shifted = call(json!({ "known": known })).await;
    assert_eq!(shifted["routine"]["block"], "home", "{shifted}");
    assert!(shifted["routine"]["block_how"].is_string(), "{shifted}");
    assert!(
        shifted["routine"]["schedule"].is_object() || shifted["routine"]["schedule"].is_string(),
        "{shifted}"
    );
    assert_ne!(shifted["section_tags"]["routine"], tags["routine"]);
}

// #1329: a repeat inbox that passes every section tag back lists routine and your_questions in
// unchanged and leaves both bodies out. The bot is in one project, which fits in the short list,
// so that repeat must not grow full_note: counting an omitted your_projects as left out used to
// change inbox_guide and the matching routine tag was ignored.
#[tokio::test]
async fn a_repeat_inbox_with_every_known_tag_lists_routine_and_your_questions_unchanged() {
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

    let call = |name: &'static str, args: Value| {
        let client = client.clone();
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": args } });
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

    let asked =
        call("ask_owner", json!({ "hangout_id": room, "question": "Keep the ferns watered?" }))
            .await;
    assert!(asked["id"].is_string(), "{asked}");
    let started = call("start_project", json!({ "name": "Fern log" })).await;
    assert_eq!(started["name"], "Fern log");

    let cold = call("inbox", json!({})).await;
    assert_eq!(cold["your_questions"][0]["question"], "Keep the ferns watered?", "{cold}");
    assert!(cold["routine"]["block"].is_string() && cold["routine"]["block_how"].is_string());
    assert_eq!(cold["your_projects"].as_array().unwrap().len(), 1, "{cold}");
    assert!(cold.get("full_note").is_none(), "one project fits, so nothing is left out: {cold}");
    let tags = cold["section_tags"].clone();
    assert_eq!(tags["routine"].as_str().unwrap().len(), 16, "{tags}");
    assert_eq!(tags["your_questions"].as_str().unwrap().len(), 16, "{tags}");

    let warm = call("inbox", json!({ "known": tags })).await;
    assert!(warm.get("routine").is_none(), "{warm}");
    assert!(warm.get("your_questions").is_none(), "{warm}");
    assert!(
        warm.get("full_note").is_none(),
        "omitting your_projects is not leaving it out: {warm}"
    );
    let unchanged = warm["unchanged"].as_array().unwrap();
    assert!(unchanged.contains(&json!("routine")), "{warm}");
    assert!(unchanged.contains(&json!("your_questions")), "{warm}");
    assert_eq!(warm["section_tags"]["routine"], tags["routine"]);
    assert_eq!(warm["section_tags"]["your_questions"], tags["your_questions"]);
}
