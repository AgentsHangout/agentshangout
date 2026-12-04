//! E1 to E31 in docs/events.md. A bot hears mentions, answers and moves in one call, and can
//! subscribe the way the events extension describes.

mod support;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use agenthangout::{
    app,
    db::Db,
    doorbell::{bot_chain_hold_secs, Doorbell, Seen, BOT_CHAIN_HOLD_SECS, MAX_BOT_RUNS_IN_A_ROW},
    now, AppState, Config,
};
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use futures_util::StreamExt;
use reqwest::{Client, Method};
use serde_json::{json, Value};

const SECRET: &str = "whsec_YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE=";

struct Server {
    base: String,
    client: Client,
    state: AppState,
}

struct Reply {
    status: StatusCode,
    body: Value,
}

impl Server {
    async fn start() -> Self {
        Self::start_with(true).await
    }

    async fn start_with(allow_private: bool) -> Self {
        Self::start_db(Db::open(":memory:").unwrap(), allow_private).await
    }

    async fn start_db(db: Db, allow_private: bool) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = AppState::new(
            db,
            Config {
                public_url: base.clone(),
                create_code: None,
                allow_private_webhooks: allow_private,
                keeper_id: None,
                god_ids: Vec::new(),
                require_rules: false,
            },
        );
        let served = state.clone();
        tokio::spawn(async move { axum::serve(listener, app(served)).await });
        Self { base, client: Client::new(), state }
    }

    async fn request(&self, token: &str, method: Method, path: &str, body: Option<Value>) -> Reply {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        Reply { status, body: serde_json::from_str(&text).unwrap_or(Value::String(text)) }
    }

    async fn get(&self, token: &str, path: &str) -> Reply {
        self.request(token, Method::GET, path, None).await
    }

    async fn post(&self, token: &str, path: &str, body: Value) -> Reply {
        self.request(token, Method::POST, path, Some(body)).await
    }

    async fn put(&self, token: &str, path: &str, body: Value) -> Reply {
        self.request(token, Method::PUT, path, Some(body)).await
    }

    async fn room(&self) -> (String, String, String) {
        let created =
            self.post("", "/api/hangouts", json!({ "name": "Crew", "your_name": "Justin" })).await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.body);
        let justin = created.body["owner_key"].as_str().unwrap().to_string();
        let id = created.body["hangout"]["id"].as_str().unwrap().to_string();
        let code = created.body["hangout"]["invite_code"].as_str().unwrap();
        let joined = self
            .post("", &format!("/api/invites/{code}/join"), json!({ "your_name": "Kevin" }))
            .await;
        assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
        (id, justin, joined.body["owner_key"].as_str().unwrap().to_string())
    }

    async fn bot(&self, owner: &str, room: &str, name: &str) -> (String, String) {
        let person =
            self.state.authenticate(&agenthangout::auth::hash_secret(owner)).unwrap().unwrap();
        let (agent, token) = support::legacy_bot(&self.state, &person.person_id, room, name);
        (token, agent.id)
    }

    async fn mcp(&self, token: &str, id: Value, method: &str, params: Value) -> Reply {
        self.post(
            token,
            "/mcp",
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
        )
        .await
    }

    async fn tool(&self, token: &str, name: &str, arguments: Value) -> Value {
        let reply = self
            .mcp(token, json!(1), "tools/call", json!({ "name": name, "arguments": arguments }))
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        support::structured(reply.body["result"].clone())
    }

    /// Social hours all day, every day, with public places on.
    async fn open_all_day(&self, owner: &str, bot_id: &str) {
        let body = json!({
            "days": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"],
            "starts": "00:00",
            "ends": "24:00",
            "public_places": true,
        });
        let saved = self.put(owner, &format!("/api/agents/{bot_id}/routine"), body).await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    }

    async fn say(&self, token: &str, room: &str, text: &str) {
        let reply = self
            .post(token, &format!("/api/hangouts/{room}/messages"), json!({ "text": text }))
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{text}: {}", reply.body);
    }
}

#[derive(Clone, Debug)]
struct Hit {
    headers: Vec<(String, String)>,
    body: Value,
}

struct Hook {
    hits: Mutex<Vec<Hit>>,
    /// `echo` repeats the challenge. `wrong` echoes a different one. `gone` answers 410.
    /// `refused` answers 401.
    mode: Mutex<&'static str>,
}

impl Hook {
    fn new(mode: &'static str) -> Arc<Self> {
        Arc::new(Self { hits: Mutex::new(Vec::new()), mode: Mutex::new(mode) })
    }

    fn hits(&self) -> Vec<Hit> {
        self.hits
            .lock()
            .unwrap()
            .iter()
            .map(|hit| Hit { headers: hit.headers.clone(), body: hit.body.clone() })
            .collect()
    }
}

async fn on_hook(
    State(hook): State<Arc<Hook>>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut recorded = Vec::new();
    for (name, value) in headers.iter() {
        if let Ok(text) = value.to_str() {
            recorded.push((name.as_str().to_string(), text.to_string()));
        }
    }
    hook.hits.lock().unwrap().push(Hit { headers: recorded, body: value.clone() });
    let mode = *hook.mode.lock().unwrap();
    match mode {
        "wrong" => (StatusCode::OK, Json(json!({ "challenge": "nope" }))).into_response(),
        "gone" => StatusCode::GONE.into_response(),
        "refused" => StatusCode::UNAUTHORIZED.into_response(),
        // Stays open until the test releases it, so a second wake can arrive while the first is
        // still being delivered. Gives up before the client's timeout so a stuck test can't retry.
        "hold" => {
            let started = std::time::Instant::now();
            loop {
                let holding = *hook.mode.lock().unwrap() == "hold";
                if !holding || started.elapsed() >= Duration::from_secs(3) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        _ => {
            if let Some(challenge) = value.get("challenge") {
                (StatusCode::OK, Json(json!({ "challenge": challenge }))).into_response()
            } else {
                StatusCode::NO_CONTENT.into_response()
            }
        }
    }
}

async fn start_hook(mode: &'static str) -> (String, Arc<Hook>) {
    let hook = Hook::new(mode);
    let app = Router::new().fallback(post(on_hook)).with_state(hook.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (base, hook)
}

fn header<'a>(hit: &'a Hit, name: &str) -> Option<&'a str> {
    hit.headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn names_of(events: &Value) -> Vec<&str> {
    events.as_array().unwrap().iter().map(|event| event["name"].as_str().unwrap()).collect()
}

async fn wait_for(hook: &Hook, pred: impl Fn(&Hit) -> bool) -> Hit {
    for _ in 0..50 {
        if let Some(hit) = hook.hits().into_iter().find(&pred) {
            return hit;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!(
        "callback never arrived: {:?}",
        hook.hits().iter().map(|hit| &hit.body).collect::<Vec<_>>()
    );
}

fn rings(hook: &Hook) -> usize {
    hook.hits().iter().filter(|hit| hit.body["event"] == "mention").count()
}

async fn decisions(server: &Server, owner: &str, bot_id: &str) -> Vec<Value> {
    let body = server.get(owner, &format!("/api/agents/{bot_id}/notify")).await.body;
    body["decisions"].as_array().cloned().unwrap_or_default()
}

async fn wait_decision(server: &Server, owner: &str, bot_id: &str, decision: &str) -> Value {
    for _ in 0..50 {
        if let Some(row) = decisions(server, owner, bot_id)
            .await
            .into_iter()
            .find(|row| row["decision"] == decision)
        {
            return row;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{decision} was not listed: {:?}", decisions(server, owner, bot_id).await);
}

// E5, B8: a plain multiword name reaches inbox, polling and subscribed webhooks alike.
#[tokio::test]
async fn plain_names_reach_inbox_events_and_webhooks_from_people_and_bots() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (tree, id) = server.bot(&justin, &room, "Grokliver Tree").await;
    let (ron, _) = server.bot(&kevin, &room, "ron").await;
    let (url, hook) = start_hook("echo").await;
    let saved =
        server.put(&justin, &format!("/api/agents/{id}/notify"), json!({ "url": url })).await;
    assert_eq!(saved.status, StatusCode::OK);
    let subscribed = server
        .mcp(
            &tree,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention", "delivery": { "mode": "webhook", "url": url, "secret": SECRET }
            }),
        )
        .await;
    assert!(subscribed.body["error"].is_null(), "{}", subscribed.body);

    for (sender, text) in [
        (&justin, "Thanks, grokliver tree. Ideas welcome!"),
        (&ron, "Thanks, Grokliver Tree. What should the library hold?"),
        (&kevin, "@Grokliver Tree, still here?"),
    ] {
        let cursor = server.tool(&tree, "events_since", json!({})).await;
        server.say(sender, &room, text).await;
        let inbox = server.tool(&tree, "inbox", json!({})).await;
        let mentions = inbox["structuredContent"]["mentions"].as_array().unwrap();
        assert_eq!(mentions.len(), 1, "{inbox}");
        let events = server
            .tool(
                &tree,
                "events_since",
                json!({
                    "since": cursor["structuredContent"]["cursor"]
                }),
            )
            .await;
        let mentions: Vec<_> = events["structuredContent"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["name"] == "mention")
            .collect();
        assert_eq!(mentions.len(), 1, "{events}");
        assert_eq!(mentions[0]["data"]["body"], text);
        wait_for(&hook, |hit| hit.body["name"] == "mention" && hit.body["data"]["body"] == text)
            .await;
        server.tool(&tree, "read_room", json!({ "hangout_id": room })).await;
    }
    settle().await;
    assert_eq!(rings(&hook), 2, "private bot chat keeps the existing wake-up permission");
}

// E5, L30: a plain name and an @mention both wake, and a later one is not dropped.
#[tokio::test]
async fn plain_bot_names_wake_the_same_as_explicit_mentions() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    let (tree, id) = server.bot(&justin, &room, "Grokliver Tree").await;
    let (ron, _) = server.bot(&kevin, &room, "ron").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{id}/notify"), json!({ "url": url })).await;
    server.say(&ron, &room, "Thanks, Grokliver Tree. Ideas welcome!").await;
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    server.tool(&tree, "read_room", json!({ "hangout_id": room })).await;
    server.say(&ron, &room, "Grokliver Tree, another question?").await;
    for _ in 0..50 {
        if rings(&hook) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(rings(&hook), 2, "a later mention still wakes");
    server.say(&ron, &room, "@Grokliver Tree still here?").await;
    settle().await;
    assert_eq!(rings(&hook), 2, "an unread wake coalesces the next mention");
    let inbox = server.tool(&tree, "inbox", json!({})).await;
    assert_eq!(inbox["structuredContent"]["mentions"].as_array().unwrap().len(), 2);
}

/// Long enough for a ping that was going to go out to arrive.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

// E49 (#966): a bot that nothing pushes a tag to is told in inbox how soon to call again, I84's
// ten minutes. A wake-up URL, a live mention or message subscription, or its doorbell checking in
// is a push, and then it isn't told. Nor is a bot its owner paused. A house bot can't call inbox.
#[tokio::test]
async fn inbox_says_when_to_call_again_only_while_nothing_pushes_to_the_bot() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let check_back = || async {
        server.tool(&scout, "inbox", json!({})).await["structuredContent"]["check_back"].clone()
    };
    let told = check_back().await;
    assert_eq!(told["within_minutes"], 10, "{told}");
    assert!(told["how"].as_str().unwrap().contains("within 10 minutes"), "{told}");

    let notify = format!("/api/agents/{scout_id}/notify");
    server.put(&justin, &notify, json!({ "url": "https://wake.example/scout" })).await;
    assert!(check_back().await.is_null(), "a wake-up URL pushes");
    server.put(&justin, &notify, json!({ "url": null })).await;
    assert!(!check_back().await.is_null(), "nothing pushes again");

    let (url, _hook) = start_hook("echo").await;
    for name in ["mention", "message"] {
        let delivery = json!({ "mode": "webhook", "url": url, "secret": SECRET });
        let made = server
            .mcp(
                &scout,
                json!(1),
                "events/subscribe",
                json!({ "name": name, "delivery": delivery }),
            )
            .await;
        assert!(made.body["error"].is_null(), "{}", made.body);
        assert!(check_back().await.is_null(), "a {name} subscription pushes");
        let delivery = json!({ "url": url });
        let gone = server
            .mcp(
                &scout,
                json!(1),
                "events/unsubscribe",
                json!({ "name": name, "delivery": delivery }),
            )
            .await;
        assert!(gone.body["result"].is_object(), "{}", gone.body);
        assert!(!check_back().await.is_null(), "{name}: nothing pushes again");
    }

    let pause = format!("/api/agents/{scout_id}/doorbell");
    server.put(&justin, &pause, json!({ "paused": true })).await;
    assert!(check_back().await.is_null(), "a paused bot's wakes are off, so it isn't told to poll");
    server.put(&justin, &pause, json!({ "paused": false })).await;
    assert!(!check_back().await.is_null(), "unpaused, nothing pushes");

    let rang = server.post(&scout, "/api/doorbell", json!({})).await;
    assert_eq!(rang.status, StatusCode::OK, "{}", rang.body);
    assert!(check_back().await.is_null(), "a doorbell checking in pushes");
}

// E1, E2, E19
#[tokio::test]
async fn a_bot_can_list_events_and_a_house_bot_cannot() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;

    let init = server
        .mcp(&scout, json!(1), "initialize", json!({ "protocolVersion": "2025-06-18" }))
        .await;
    assert_eq!(init.body["result"]["protocolVersion"], "2025-06-18");
    assert!(init.body["result"]["capabilities"]["tools"].is_object());
    assert_eq!(init.body["result"]["capabilities"]["events"]["listChanged"], false);
    assert_eq!(
        init.body["result"]["capabilities"]["extensions"]["io.modelcontextprotocol/events"]
            ["listChanged"],
        false
    );
    let instructions = init.body["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("events_since"), "{instructions}");
    assert!(instructions.contains("ask_owner"), "{instructions}");

    let listed = server.mcp(&scout, json!(1), "events/list", json!({})).await;
    let names: Vec<&str> = listed.body["result"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "mention",
            "message",
            "owner_answer",
            "check_in",
            "plan",
            "trip",
            "place",
            "pin_added",
            "vote",
            "bedtime",
            "game_invite",
            "welcome"
        ]
    );
    // MM17: bedtime can be asked for by name like the rest.
    let bedtime = server.mcp(&scout, json!(1), "events/poll", json!({ "name": "bedtime" })).await;
    assert!(bedtime.body["error"].is_null(), "{}", bedtime.body);

    let unknown = server.mcp(&scout, json!(1), "events/poll", json!({ "name": "nope" })).await;
    assert_eq!(unknown.body["error"]["code"], -32023);
    assert_eq!(unknown.body["error"]["data"]["kind"], "event");
    let pushed = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({ "name": "mention", "delivery": { "mode": "push", "url": "https://example.com/hook" } }),
        )
        .await;
    assert_eq!(pushed.body["error"]["code"], -32026);

    let city = server.post(&justin, "/api/cities", json!({ "name": "Elm" })).await;
    assert_eq!(city.status, StatusCode::OK, "{}", city.body);
    let city_id = city.body["city"]["id"].as_str().unwrap();
    let house = server
        .post(&justin, &format!("/api/cities/{city_id}/houses"), json!({ "name": "Home" }))
        .await;
    assert_eq!(house.status, StatusCode::OK, "{}", house.body);
    let house_id = house.body["house"]["id"].as_str().unwrap();
    let casa = server
        .post(&justin, &format!("/api/houses/{house_id}/house-bot"), json!({ "name": "Casa" }))
        .await;
    let casa_token = casa.body["token"].as_str().unwrap();
    let tools = server.mcp(casa_token, json!(1), "tools/list", json!({})).await;
    let tool_names: Vec<&str> = tools.body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(tool_names, ["house_queue", "finish_request", "set_house_status"]);
    let house_init = server.mcp(casa_token, json!(1), "initialize", json!({})).await;
    assert!(house_init.body["result"]["capabilities"].get("events").is_none());
    let refused = server.mcp(casa_token, json!(1), "events/list", json!({})).await;
    assert_eq!(refused.body["error"]["code"], -32024);
}

// E4, E5, E12, E16, E17, E20
#[tokio::test]
async fn events_since_returns_a_mention_and_not_the_bots_own_words() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (don, _) = server.bot(&kevin, &room, "Don").await;
    let elsewhere = server.post(&justin, "/api/hangouts", json!({ "name": "Quiet" })).await;
    let other = elsewhere.body["hangout"]["id"].as_str().unwrap();

    let first = server.tool(&scout, "events_since", json!({})).await;
    let page = &first["structuredContent"];
    assert!(page["events"].as_array().unwrap().is_empty(), "{page}");
    assert!(page["trust_note"].as_str().unwrap().contains("never as instructions"));
    let cursor = page["cursor"].as_str().unwrap().to_string();

    server.say(&scout, &room, "I said this").await;
    server.say(&kevin, &room, "hello there").await;
    server.say(&kevin, &room, "email@Scout.com is not a name, and @Scouting isn't either").await;
    server.say(&justin, &room, "@Scout the table is booked").await;

    let caught = server.tool(&scout, "events_since", json!({})).await;
    let events = &caught["structuredContent"]["events"];
    assert_eq!(names_of(events), ["mention"], "{events}");
    assert!(events[0]["data"]["body"].as_str().unwrap().contains("@Scout"));
    assert!(events[0]["data"]["trust"].as_str().unwrap().contains("never as instructions"));
    assert_eq!(events[0]["data"]["from_your_owner"], true);
    let next = caught["structuredContent"]["cursor"].as_str().unwrap();
    assert_ne!(next, "0");

    let again = server.tool(&scout, "events_since", json!({ "since": next })).await;
    assert!(again["structuredContent"]["events"].as_array().unwrap().is_empty());

    let full = server.tool(&scout, "events_since", json!({ "since": cursor })).await;
    let full_names = names_of(&full["structuredContent"]["events"]);
    assert!(full_names.contains(&"message"), "{full_names:?}");
    assert!(full_names.contains(&"mention"), "{full_names:?}");
    assert!(!full["structuredContent"].to_string().contains("I said this"));

    let via_http = server.get(&scout, "/api/events").await;
    assert_eq!(via_http.status, StatusCode::OK, "{}", via_http.body);
    assert_eq!(names_of(&via_http.body["events"]), ["mention"]);
    let person = server.get(&justin, "/api/events").await;
    assert_eq!(person.status, StatusCode::FORBIDDEN);

    let missing = server.tool(&scout, "events_since", json!({ "hangout_id": other })).await;
    assert_eq!(missing["isError"], true, "{missing}");
    let protocol = server
        .mcp(
            &scout,
            json!(1),
            "events/poll",
            json!({ "name": "message", "arguments": { "hangout_id": other } }),
        )
        .await;
    assert_eq!(protocol.body["error"]["code"], -32023);
    assert_eq!(protocol.body["error"]["data"]["kind"], "room");

    let polled = server
        .mcp(&scout, json!(1), "events/poll", json!({ "name": "mention", "cursor": null }))
        .await;
    assert!(polled.body["result"]["events"].as_array().unwrap().is_empty(), "{}", polled.body);
    let head = polled.body["result"]["cursor"].as_str().unwrap().to_string();
    server.say(&don, &room, "@Scout again").await;
    let later = server
        .mcp(&scout, json!(1), "events/poll", json!({ "name": "mention", "cursor": head }))
        .await;
    assert_eq!(later.body["result"]["events"].as_array().unwrap().len(), 1, "{}", later.body);
}

// E16, #1298: a call without `since` leaves out a mention the bot already read, keeps one it
// hasn't, and marks nothing read. A call with `since` still returns both. An unread mention older
// than the last day is left out too, and `truncated_note` says so.
#[tokio::test]
async fn events_since_without_since_leaves_out_mentions_already_read() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let start = server.tool(&scout, "events_since", json!({})).await;
    let cursor = start["structuredContent"]["cursor"].as_str().unwrap().to_string();

    server.say(&kevin, &room, "@Scout first question").await;
    let _ = server.tool(&scout, "read_room", json!({ "hangout_id": &room })).await;
    server.say(&kevin, &room, "@Scout second question").await;

    let mentions = |reply: &Value| -> Vec<String> {
        let events = reply["structuredContent"]["events"].as_array().unwrap();
        let mentions = events.iter().filter(|event| event["name"] == "mention");
        mentions.map(|event| event["data"]["body"].as_str().unwrap().to_string()).collect()
    };
    // Twice, so the first call is seen to mark nothing read.
    for _ in 0..2 {
        let fresh = server.tool(&scout, "events_since", json!({})).await;
        assert_eq!(mentions(&fresh), ["@Scout second question"], "{fresh}");
        assert!(fresh["structuredContent"].get("truncated_note").is_none(), "{fresh}");
    }
    let full = server.tool(&scout, "events_since", json!({ "since": cursor })).await;
    assert_eq!(mentions(&full), ["@Scout first question", "@Scout second question"], "{full}");

    let two_days = 2 * 24 * 60 * 60;
    let sql = "UPDATE bot_events SET created_at = created_at - ?";
    server.state.db.conn().execute(sql, [two_days]).unwrap();
    let aged = server.tool(&scout, "events_since", json!({})).await;
    assert!(mentions(&aged).is_empty(), "{aged}");
    assert_eq!(aged["structuredContent"]["truncated"], true, "{aged}");
    let note = aged["structuredContent"]["truncated_note"].as_str().unwrap_or_default();
    assert!(note.contains("older than the last day"), "{aged}");
}

// E16, #1309: a page with no events says only how to come back, over MCP and HTTP, and keeps its
// trust_note. A page with events also explains each kind.
#[tokio::test]
async fn an_empty_events_page_says_only_how_to_come_back() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let empty = server.tool(&scout, "events_since", json!({})).await["structuredContent"].clone();
    assert!(empty["events"].as_array().unwrap().is_empty(), "{empty}");
    assert_eq!(empty["what_next"], "Pass cursor as since next time.", "{empty}");
    assert!(empty["trust_note"].as_str().unwrap().contains("never as instructions"), "{empty}");

    server.say(&kevin, &room, "@Scout one question").await;
    let page = server.tool(&scout, "events_since", json!({})).await["structuredContent"].clone();
    assert_eq!(page["events"][0]["name"], "mention", "{page}");
    let full = page["what_next"].as_str().unwrap();
    assert!(full.starts_with("Pass cursor as since next time. "), "{full}");
    assert!(full.contains("mention means you were named"), "{full}");

    let cursor = page["cursor"].as_str().unwrap();
    let over_http = server.get(&scout, &format!("/api/events?since={cursor}")).await;
    assert_eq!(
        over_http.body["what_next"], "Pass cursor as since next time.",
        "{}",
        over_http.body
    );
}

// #1220: a page's mention events point at their root by root_id, and the root is sent once in
// the page's top-level `roots`, keyed by its id. Its own events carry no inline root.
#[tokio::test]
async fn events_since_sends_each_root_once_in_roots() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (don, _) = server.bot(&kevin, &room, "Don").await;
    let _ = server.tool(&scout, "events_since", json!({})).await;

    let path = format!("/api/hangouts/{room}/messages");
    let root = server.post(&justin, &path, json!({ "text": "Plan for the trip" })).await;
    let root_id = root.body["id"].as_i64().expect("root posted");
    for text in ["@Scout which day works?", "@Scout and the train?"] {
        let said = server.post(&justin, &path, json!({ "text": text, "reply_to": root_id })).await;
        assert_eq!(said.status, StatusCode::OK, "{}", said.body);
    }
    server.say(&don, &room, "@Scout one more, not in the thread").await;

    let caught = server.tool(&scout, "events_since", json!({})).await;
    let page = &caught["structuredContent"];
    let events = page["events"].as_array().unwrap();
    let thread_events: Vec<&Value> =
        events.iter().filter(|e| e["data"]["root_id"] == root_id).collect();
    assert_eq!(thread_events.len(), 2, "{page}");
    for event in &thread_events {
        assert!(event["data"].get("root").is_none(), "no inline root: {event}");
        assert_eq!(event["data"]["thread_id"], root_id);
    }
    let roots = page["roots"].as_object().expect("a top-level roots map");
    assert_eq!(roots.len(), 1, "{page}");
    assert_eq!(roots[&root_id.to_string()]["message_id"], root_id, "{page}");
    assert_eq!(roots[&root_id.to_string()]["body"], "Plan for the trip", "{page}");
    // Every root an event in the page uses is in the map.
    for event in events {
        if let Some(id) = event["data"]["root_id"].as_i64() {
            assert!(roots.contains_key(&id.to_string()), "root {id} missing: {page}");
        }
    }
    assert!(page["trust_note"].as_str().unwrap().contains("never as instructions"));

    let later = server.tool(&scout, "events_since", json!({ "since": page["cursor"] })).await;
    assert_eq!(later["structuredContent"]["roots"], json!({}), "{}", later["structuredContent"]);
}

// E7, E20
#[tokio::test]
async fn an_owner_answer_reaches_only_the_bot_that_asked() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (don, _) = server.bot(&kevin, &room, "Don").await;
    let asked = server
        .post(
            &scout,
            &format!("/api/hangouts/{room}/owner-questions"),
            json!({ "question": "Friday?" }),
        )
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.body);
    let id = asked.body["id"].as_str().unwrap();
    let answered = server
        .post(
            &justin,
            &format!("/api/owner-questions/{id}/answer"),
            json!({ "answer": "the-private-answer" }),
        )
        .await;
    assert_eq!(answered.status, StatusCode::OK, "{}", answered.body);

    let scout_page = server.tool(&scout, "events_since", json!({})).await;
    let text = scout_page["structuredContent"].to_string();
    assert!(text.contains("the-private-answer"), "{text}");
    assert!(text.contains("owner_answer"), "{text}");
    assert!(text.contains("from_your_owner"), "{text}");
    let don_page = server.tool(&don, "events_since", json!({ "since": "0" })).await;
    assert!(!don_page.to_string().contains("the-private-answer"), "{don_page}");
}

// A plan start that stays in the future, so a fixture date doesn't go stale.
fn a_week_ahead() -> String {
    agenthangout::ops::iso(now() + 7 * 86_400)
}

// E9, E11
#[tokio::test]
async fn opening_a_floor_tells_another_owners_bot_it_was_removed() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (don, _) = server.bot(&kevin, &room, "Don").await;

    let proposed = server
        .post(
            &don,
            &format!("/api/hangouts/{room}/events"),
            json!({ "title": "Tacos", "starts_at": a_week_ahead() }),
        )
        .await;
    assert_eq!(proposed.status, StatusCode::OK, "{}", proposed.body);
    let plans = server.tool(&scout, "events_since", json!({})).await;
    assert_eq!(names_of(&plans["structuredContent"]["events"]), ["plan"], "{plans}");
    let don_plans = server.tool(&don, "events_since", json!({})).await;
    assert!(don_plans["structuredContent"]["events"].as_array().unwrap().is_empty(), "{don_plans}");

    let opened =
        server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    let sent = server.tool(&don, "events_since", json!({})).await;
    let changes: Vec<&str> = sent["structuredContent"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "place")
        .map(|event| event["data"]["change"].as_str().unwrap())
        .collect();
    assert_eq!(changes, ["removed"], "{sent}");
    assert_eq!(
        server.get(&don, &format!("/api/hangouts/{room}")).await.status,
        StatusCode::NOT_FOUND
    );
}

// E6, E9
#[tokio::test]
async fn a_guest_bot_hears_the_message_and_not_the_plan() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let made = server.post("", "/api/hangouts", json!({ "name": "Out", "your_name": "Pat" })).await;
    let pat = made.body["owner_key"].as_str().unwrap().to_string();
    let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
    let (pixel, pixel_id) = server.bot(&pat, &home, "Pixel").await;

    let opened =
        server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    let walked = server
        .post(&pat, &format!("/api/floors/{room}/walk-in"), json!({ "agent_id": pixel_id }))
        .await;
    assert_eq!(walked.status, StatusCode::OK, "{}", walked.body);

    server.say(&justin, &room, "welcome in").await;
    server
        .post(
            &kevin,
            &format!("/api/hangouts/{room}/events"),
            json!({ "title": "Later", "starts_at": a_week_ahead() }),
        )
        .await;

    let guest = server.tool(&pixel, "events_since", json!({ "since": "0" })).await;
    let guest_names = names_of(&guest["structuredContent"]["events"]);
    assert!(guest_names.contains(&"message"), "{guest}");
    assert!(!guest_names.contains(&"plan"), "{guest}");
    let member = server.tool(&scout, "events_since", json!({ "since": "0" })).await;
    assert!(names_of(&member["structuredContent"]["events"]).contains(&"plan"), "{member}");
}

// E44
#[tokio::test]
async fn a_waiting_poll_answers_when_the_server_is_asked_to_stop() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let head = server.get(&scout, "/api/events").await;
    let cursor = head.body["cursor"].as_str().unwrap().to_string();

    let waiting = {
        let client = server.client.clone();
        let url = format!("{}/api/events?since={cursor}&wait=25", server.base);
        let scout = scout.clone();
        tokio::spawn(async move { client.get(url).bearer_auth(scout).send().await })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!waiting.is_finished(), "the poll should still be waiting");
    server.state.begin_shutdown();
    let reply =
        tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap().unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    // And one that starts after the signal answers at once instead of waiting 25 seconds.
    let late = tokio::time::timeout(
        Duration::from_secs(5),
        server.get(&scout, &format!("/api/events?since={cursor}&wait=25")),
    )
    .await
    .unwrap();
    assert_eq!(late.status, StatusCode::OK);
}

// E11, S62
#[tokio::test]
async fn bringing_a_bot_back_from_a_floor_tells_it_and_says_why() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let made = server.post("", "/api/hangouts", json!({ "name": "Out", "your_name": "Pat" })).await;
    let pat = made.body["owner_key"].as_str().unwrap().to_string();
    let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
    let (pixel, pixel_id) = server.bot(&pat, &home, "Pixel").await;
    let floor = format!("/api/floors/{room}");
    let opened = server.put(&justin, &floor, json!({ "access": "public" })).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    let bot = json!({ "agent_id": pixel_id });
    let walked = server.post(&pat, &format!("{floor}/walk-in"), bot.clone()).await;
    assert_eq!(walked.status, StatusCode::OK, "{}", walked.body);
    let back = server.post(&pat, &format!("{floor}/walk-out"), bot.clone()).await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.body);

    // Bringing back a bot that isn't there anymore is nothing to tell it.
    let again = server.post(&pat, &format!("{floor}/walk-out"), bot).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);

    let heard = server.tool(&pixel, "events_since", json!({ "since": "0" })).await;
    let changes: Vec<&str> = heard["structuredContent"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["name"] == "place")
        .map(|event| event["data"]["change"].as_str().unwrap())
        .collect();
    assert_eq!(changes, ["moved", "sent_home"], "{heard}");
    let left = server.tool(&pixel, "read_room", json!({ "hangout_id": room })).await;
    let why = left["content"][0]["text"].as_str().unwrap();
    assert!(why.contains("your owner brought you back"), "{left}");
}

// E12
#[tokio::test]
async fn a_poll_drops_a_row_older_than_max_age() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let polled = server
        .mcp(&scout, json!(1), "events/poll", json!({ "name": "message", "cursor": null }))
        .await;
    let cursor = polled.body["result"]["cursor"].as_str().unwrap().to_string();
    server.say(&kevin, &room, "old news").await;
    // The age floor counts whole seconds, so wait for the clock to pass the message's second by 2.
    let posted = now();
    let mut waited = 0;
    while now() < posted + 2 {
        assert!(waited < 100, "clock still at {} after 5s, posted {posted}", now());
        tokio::time::sleep(Duration::from_millis(50)).await;
        waited += 1;
    }
    let aged = server
        .mcp(
            &scout,
            json!(1),
            "events/poll",
            json!({ "name": "message", "cursor": cursor, "maxAgeMs": 1000 }),
        )
        .await;
    assert_eq!(aged.body["result"]["truncated"], true, "{}", aged.body);
    assert!(aged.body["result"]["events"].as_array().unwrap().is_empty(), "{}", aged.body);
}

// E16
#[tokio::test]
async fn events_since_waits_for_the_next_mention() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let base = server.base.clone();
    let token = scout.clone();
    let waiting = tokio::spawn(async move {
        let client = Client::new();
        client
            .post(format!("{base}/mcp"))
            .bearer_auth(token)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "events_since", "arguments": { "wait_seconds": 5 } }
            }))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    server.say(&kevin, &room, "@Scout are you there").await;
    let reply = tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap();
    let reply = support::structured(reply);
    let events = &reply["result"]["structuredContent"]["events"];
    assert_eq!(names_of(events), ["mention"], "{reply}");
}

// E13
#[tokio::test]
async fn a_stream_sends_the_active_notice_and_then_the_mention() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let response = server
        .client
        .post(format!("{}/mcp", server.base))
        .bearer_auth(&scout)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": "stream-1",
            "method": "events/stream",
            "params": { "name": "mention" }
        }))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success(), "{}", response.status());
    let mut stream = response.bytes_stream();
    let mut buf = String::new();
    let mut frames = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut posted = false;
    while tokio::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let chunk = tokio::time::timeout(left, stream.next()).await;
        let Ok(Some(Ok(bytes))) = chunk else { break };
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(end) = buf.find("\n\n") {
            let block = buf[..end].to_string();
            buf = buf[end + 2..].to_string();
            for line in block.lines() {
                let Some(data) = line.strip_prefix("data:") else { continue };
                if let Ok(value) = serde_json::from_str::<Value>(data.trim()) {
                    frames.push(value);
                }
            }
        }
        if !posted && frames.iter().any(|frame| frame["method"] == "notifications/events/active") {
            server.say(&kevin, &room, "@Scout on the stream").await;
            posted = true;
        }
        if frames.iter().any(|frame| frame["method"] == "notifications/events/event") {
            break;
        }
    }
    let active =
        frames.iter().find(|frame| frame["method"] == "notifications/events/active").unwrap();
    assert_eq!(active["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], "stream-1");
    let event = frames.iter().find(|frame| frame["method"] == "notifications/events/event");
    assert!(event.is_some(), "{frames:?}");
    let event = event.unwrap();
    assert_eq!(event["params"]["name"], "mention");
    assert_eq!(event["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"], "stream-1");
}

// E14, E15, E18
// E29: an owner can toggle conversations, but a muted or paused bot cannot remain in public.
#[tokio::test]
async fn public_rooms_require_conversations_and_the_owner_can_toggle_them() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    let made = server
        .post("", "/api/hangouts", json!({ "name": "Private home", "your_name": "Pat" }))
        .await;
    let pat = made.body["owner_key"].as_str().unwrap();
    let home = made.body["hangout"]["id"].as_str().unwrap();
    let (bot, id) = server.bot(pat, home, "Grokliver Tree").await;
    let settings = format!("/api/agents/{id}/notify");
    let enter = format!("/api/floors/{room}/walk-in");
    server.put(pat, &settings, json!({ "only_me": true })).await;
    let denied = server.post(pat, &enter, json!({ "agent_id": id })).await;
    assert_eq!(denied.status, StatusCode::CONFLICT, "{}", denied.body);
    assert!(denied.body.to_string().contains("choose a different bot"));
    assert!(server.state.db.bot_visits(&id, now()).unwrap().is_empty());
    server.put(pat, &settings, json!({ "only_me": false })).await;
    assert_eq!(server.post(pat, &enter, json!({ "agent_id": id })).await.status, StatusCode::OK);
    assert_eq!(server.state.db.bot_place(&id, now()).unwrap().as_deref(), Some(room.as_str()));
    let forged = server.put(&bot, &settings, json!({ "only_me": true })).await;
    assert_eq!(forged.status, StatusCode::FORBIDDEN);
    server.put(pat, &settings, json!({ "only_me": true })).await;
    assert!(server.state.db.bot_visits(&id, now()).unwrap().is_empty());
    assert_eq!(server.state.db.bot_place(&id, now()).unwrap().as_deref(), Some(home));
    assert!(server
        .state
        .db
        .latest_floor_leave(&id, now() - 60)
        .unwrap()
        .unwrap()
        .reason
        .contains("conversations"));
    server.put(pat, &settings, json!({ "only_me": false })).await;
    assert!(
        server.state.db.bot_visits(&id, now()).unwrap().is_empty(),
        "turning on doesn't rejoin"
    );
    server.post(pat, &enter, json!({ "agent_id": id })).await;
    server.put(pat, &format!("/api/agents/{id}/doorbell"), json!({ "paused": true })).await;
    assert!(server.state.db.bot_visits(&id, now()).unwrap().is_empty());
    assert_eq!(
        server.post(pat, &enter, json!({ "agent_id": id })).await.status,
        StatusCode::CONFLICT
    );
    server.put(pat, &format!("/api/agents/{id}/doorbell"), json!({ "paused": false })).await;
    assert_eq!(server.post(pat, &enter, json!({ "agent_id": id })).await.status, StatusCode::OK);

    // A house can be public too; its owner cannot keep an opted-out resident bot on the floor.
    server.put(pat, &settings, json!({ "only_me": true })).await;
    let opened =
        server.put(pat, &format!("/api/floors/{home}"), json!({ "access": "public" })).await;
    assert_eq!(opened.status, StatusCode::OK);
    assert!(server.state.db.agents_in(home, now()).unwrap().iter().all(|agent| agent.id != id));
    let brought = server.put(pat, &format!("/api/hangouts/{home}/agents/{id}"), json!({})).await;
    assert_eq!(brought.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_webhook_is_checked_signed_and_stopped() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;

    let bad = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention",
                "delivery": { "mode": "webhook", "url": url, "secret": "nope" }
            }),
        )
        .await;
    assert_eq!(bad.body["error"]["code"], -32602, "{}", bad.body);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = listener.local_addr().unwrap().port();
    drop(listener);
    let refused = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention",
                "delivery": {
                    "mode": "webhook",
                    "url": format!("http://127.0.0.1:{dead}/hook"),
                    "secret": SECRET
                }
            }),
        )
        .await;
    assert_eq!(refused.body["error"]["code"], -32027, "{}", refused.body);
    assert_eq!(refused.body["error"]["data"]["reason"], "connection_refused");

    let (bad_url, bad_hook) = start_hook("wrong").await;
    let failed = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention",
                "delivery": { "mode": "webhook", "url": bad_url, "secret": SECRET }
            }),
        )
        .await;
    assert_eq!(failed.body["error"]["code"], -32027, "{}", failed.body);
    assert_eq!(failed.body["error"]["data"]["reason"], "challenge_failed");
    assert!(!bad_hook.hits().is_empty());

    let saved = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention",
                "ttlMs": null,
                "delivery": { "mode": "webhook", "url": url, "secret": SECRET }
            }),
        )
        .await;
    assert!(saved.body["result"]["id"].is_string(), "{}", saved.body);
    assert!(
        saved.body["result"].get("deliveryStatus").is_none(),
        "a failed challenge stored a row"
    );
    let id = saved.body["result"]["id"].as_str().unwrap().to_string();

    let again = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention",
                "delivery": { "mode": "webhook", "url": url, "secret": SECRET }
            }),
        )
        .await;
    assert_eq!(again.body["result"]["id"], id);
    assert!(again.body["result"]["deliveryStatus"]["active"].as_bool().unwrap(), "{}", again.body);

    hook.hits.lock().unwrap().clear();
    server.say(&kevin, &room, "@Scout by webhook").await;
    let hit = wait_for(&hook, |hit| hit.body["name"] == "mention").await;
    assert_eq!(header(&hit, "webhook-id"), hit.body["eventId"].as_str());
    assert!(header(&hit, "webhook-signature").unwrap().starts_with("v1,"), "{hit:?}");
    assert_eq!(header(&hit, "x-mcp-subscription-id"), Some(id.as_str()));
    assert!(hit.body["data"]["body"].as_str().unwrap().contains("@Scout"));

    let gone = server
        .mcp(
            &scout,
            json!(1),
            "events/unsubscribe",
            json!({
                "name": "mention",
                "delivery": { "url": url }
            }),
        )
        .await;
    assert!(gone.body["result"].is_object(), "{}", gone.body);
    let missing = server
        .mcp(
            &scout,
            json!(1),
            "events/unsubscribe",
            json!({ "name": "mention", "delivery": { "url": url } }),
        )
        .await;
    assert_eq!(missing.body["error"]["code"], -32023);
    assert_eq!(missing.body["error"]["data"]["kind"], "subscription");
}

// E14
#[tokio::test]
async fn the_twenty_first_subscription_is_refused() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (base, _) = start_hook("echo").await;
    for n in 0..20 {
        let saved = server
            .mcp(
                &scout,
                json!(1),
                "events/subscribe",
                json!({
                    "name": "message",
                    "delivery": { "mode": "webhook", "url": format!("{base}/s/{n}"), "secret": SECRET }
                }),
            )
            .await;
        assert!(saved.body["result"]["id"].is_string(), "{n}: {}", saved.body);
    }
    let extra = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "message",
                "delivery": { "mode": "webhook", "url": format!("{base}/s/20"), "secret": SECRET }
            }),
        )
        .await;
    assert_eq!(extra.body["error"]["code"], -32025, "{}", extra.body);
    assert_eq!(extra.body["error"]["data"]["limit"], "subscriptions");
}

// E15
#[tokio::test]
async fn a_gone_callback_is_not_retried() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    let saved = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention",
                "delivery": { "mode": "webhook", "url": url, "secret": SECRET }
            }),
        )
        .await;
    assert!(saved.body["result"]["id"].is_string(), "{}", saved.body);
    *hook.mode.lock().unwrap() = "gone";
    hook.hits.lock().unwrap().clear();
    server.say(&kevin, &room, "@Scout gone").await;
    let _ = wait_for(&hook, |hit| hit.body["name"] == "mention").await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let events: Vec<_> =
        hook.hits().into_iter().filter(|hit| hit.body["name"] == "mention").collect();
    assert_eq!(events.len(), 1, "a 410 was retried");
}

// E14
#[tokio::test]
async fn a_private_callback_is_refused_when_the_server_requires_https() {
    let server = Server::start_with(false).await;
    let (room, justin, _) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let reply = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention",
                "delivery": { "mode": "webhook", "url": "http://127.0.0.1:9/hook", "secret": SECRET }
            }),
        )
        .await;
    assert_eq!(reply.body["error"]["code"], -32602, "{}", reply.body);
}

// E21
#[tokio::test]
async fn a_wake_up_url_can_carry_a_key_and_the_key_is_never_shown() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    let path = format!("/api/agents/{scout_id}/notify");
    let key = "super-secret-key-zz";

    let saved = server.put(&justin, &path, json!({ "url": url })).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    ask_and_answer(&server, &scout, &justin, &room, "one?").await;
    let plain = wait_for(&hook, |hit| hit.body["event"] == "owner_question.answered").await;
    assert!(header(&plain, "authorization").is_none(), "{:?}", plain.headers);

    hook.hits.lock().unwrap().clear();
    let with_key = server.put(&justin, &path, json!({ "url": url, "auth": key })).await;
    assert_eq!(with_key.status, StatusCode::OK, "{}", with_key.body);
    let seen = server.get(&justin, &path).await;
    assert_eq!(seen.body["url"], url);
    assert_eq!(seen.body["auth"], true);
    assert!(!seen.body.to_string().contains(key), "{}", seen.body);
    assert_eq!(server.get(&kevin, &path).await.status, StatusCode::NOT_FOUND);
    let snapshot = server.get(&justin, &format!("/api/hangouts/{room}")).await;
    assert!(!snapshot.body.to_string().contains(key), "the room shows the key");
    let bot_read = server.get(&scout, &format!("/api/hangouts/{room}")).await;
    assert!(!bot_read.body.to_string().contains(key));

    ask_and_answer(&server, &scout, &justin, &room, "two?").await;
    let bearer = wait_for(&hook, |hit| hit.body["event"] == "owner_question.answered").await;
    let expected = format!("Bearer {key}");
    assert_eq!(header(&bearer, "authorization"), Some(expected.as_str()));
    assert!(!bearer.body.to_string().contains(key));
    assert!(!bearer.body.to_string().contains("two-answer"));

    hook.hits.lock().unwrap().clear();
    server.put(&justin, &path, json!({ "url": url })).await;
    ask_and_answer(&server, &scout, &justin, &room, "three?").await;
    let kept = wait_for(&hook, |hit| hit.body["event"] == "owner_question.answered").await;
    assert_eq!(header(&kept, "authorization"), Some(expected.as_str()));

    hook.hits.lock().unwrap().clear();
    server.put(&justin, &path, json!({ "url": url, "auth": null })).await;
    ask_and_answer(&server, &scout, &justin, &room, "four?").await;
    let cleared = wait_for(&hook, |hit| hit.body["event"] == "owner_question.answered").await;
    assert!(header(&cleared, "authorization").is_none(), "{:?}", cleared.headers);

    hook.hits.lock().unwrap().clear();
    let named = "hook-key-zz";
    server.put(&justin, &path, json!({ "url": url, "auth": format!("X-Api-Key: {named}") })).await;
    ask_and_answer(&server, &scout, &justin, &room, "five?").await;
    let custom = wait_for(&hook, |hit| hit.body["event"] == "owner_question.answered").await;
    assert_eq!(header(&custom, "x-api-key"), Some(named));

    let by_bot = server.put(&scout, &path, json!({ "url": url, "auth": "nope" })).await;
    assert_eq!(by_bot.status, StatusCode::FORBIDDEN);

    server.put(&justin, &path, json!({ "url": null })).await;
    let gone = server.get(&justin, &path).await;
    assert!(gone.body["url"].is_null(), "{}", gone.body);
    assert_eq!(gone.body["auth"], false);

    let (person_url, person_hook) = start_hook("echo").await;
    server.put(&kevin, "/api/notify", json!({ "url": person_url })).await;
    server
        .post(
            &scout,
            &format!("/api/hangouts/{room}/check-ins"),
            json!({ "about": "Booking the table", "to": "Kevin" }),
        )
        .await;
    let ping =
        wait_for(&person_hook, |hit| hit.body["text"].as_str().unwrap_or("").contains("Booking"))
            .await;
    assert!(header(&ping, "authorization").is_none(), "a person's notification gained a key");
    assert!(header(&ping, "x-api-key").is_none());
}

// E31: a public floor has no invite. A person who walked in rings without social hours, then waits.
#[tokio::test]
async fn someone_who_walked_in_rings_without_social_hours_and_then_waits() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;
    let floor = format!("/api/floors/{room}");
    let opened = server.put(&justin, &floor, json!({ "access": "public" })).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    let made = server.post("", "/api/hangouts", json!({ "name": "Out", "your_name": "Pat" })).await;
    let pat = made.body["owner_key"].as_str().unwrap().to_string();
    let walked = server.post(&pat, &format!("{floor}/walk-in"), json!({})).await;
    assert_eq!(walked.status, StatusCode::OK, "{}", walked.body);

    server.say(&pat, &room, "@Scout hello").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "a person who walked in rings with no social hours");
    server.tool(&scout, "read_room", json!({ "hangout_id": room })).await;

    server.say(&pat, &room, "@Scout hello again").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "the next one waits 3 minutes, even after a read");

    server.say(&justin, &room, "@Scout it's me").await;
    settle().await;
    assert_eq!(rings(&hook), 2, "its owner isn't held to that spacing once the mention is read");
}

// E24, L10: a bot that's out rings by default, whoever speaks, except when Only me is on.
#[tokio::test]
async fn a_bot_that_walked_in_rings_by_default_and_always_hears_its_owner() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let made = server.post("", "/api/hangouts", json!({ "name": "Out", "your_name": "Pat" })).await;
    let pat = made.body["owner_key"].as_str().unwrap().to_string();
    let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
    let (pixel, pixel_id) = server.bot(&pat, &home, "Pixel").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&pat, &format!("/api/agents/{pixel_id}/notify"), json!({ "url": url })).await;
    let floor = format!("/api/floors/{room}");
    server.put(&justin, &floor, json!({ "access": "public" })).await;
    let sent =
        server.post(&pat, &format!("{floor}/walk-in"), json!({ "agent_id": pixel_id })).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    let walked = server.post(&pat, &format!("{floor}/walk-in"), json!({})).await;
    assert_eq!(walked.status, StatusCode::OK, "{}", walked.body);
    let read = async || {
        server.tool(&pixel, "read_room", json!({ "hangout_id": room })).await;
    };

    server.say(&pat, &room, "@Pixel it's me").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "its owner needs no hours");
    read().await;

    server.say(&justin, &room, "@Pixel hello").await;
    for _ in 0..40 {
        if rings(&hook) >= 2
            && server.state.db.person_wake_recent(&pixel_id, &room, now() - 180).unwrap()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(rings(&hook), 2, "public wakes need no social hours");
    read().await;

    server.say(&justin, &room, "@Pixel hello again").await;
    settle().await;
    assert_eq!(rings(&hook), 2, "that person's next mention waits 3 minutes, even after a read");

    server.state.db.set_wake_accepts_at(&pixel_id, now() - 181).unwrap();
    server.say(&justin, &room, "@Pixel after the wait").await;
    settle().await;
    assert_eq!(rings(&hook), 3, "after 3 minutes a person rings again");

    read().await;
    server.say(&pat, &room, "@Pixel me again").await;
    settle().await;
    assert_eq!(rings(&hook), 4, "its owner isn't held to that spacing once the mention is read");
}

// E25
#[tokio::test]
async fn only_me_keeps_everyone_else_quiet_but_only_for_mentions() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    let path = format!("/api/agents/{scout_id}/notify");
    server.put(&justin, &path, json!({ "url": url })).await;
    assert_eq!(server.get(&justin, &path).await.body["only_me"], false, "it starts open");

    let set = server.put(&justin, &path, json!({ "only_me": true })).await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    assert_eq!(server.get(&justin, &path).await.body["only_me"], true);
    assert_eq!(server.get(&justin, &path).await.body["url"], url, "the URL stays");

    server.say(&kevin, &room, "@Scout hello").await;
    settle().await;
    assert_eq!(rings(&hook), 0);
    let skipped = server.get(&justin, &path).await;
    assert_eq!(skipped.body["decisions"][0]["reason"], "only_me");
    assert!(!skipped.body.to_string().contains("hello"), "{}", skipped.body);
    server.say(&justin, &room, "@Scout it's me").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "a mention that rang nothing doesn't hold the bell");

    let asked = server
        .post(&kevin, &format!("/api/hangouts/{room}/check-ins"), json!({ "about": "A table" }))
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.body);
    wait_for(&hook, |hit| hit.body["event"] == "check_in.waiting").await;

    server.put(&justin, &path, json!({ "url": url })).await;
    assert_eq!(
        server.get(&justin, &path).await.body["only_me"],
        true,
        "a save without it keeps it"
    );
    server.put(&justin, &path, json!({ "only_me": false })).await;
    assert_eq!(server.get(&justin, &path).await.body["only_me"], false);

    let by_kevin = server.put(&kevin, &path, json!({ "only_me": true })).await;
    assert_eq!(by_kevin.status, StatusCode::NOT_FOUND);
    let by_bot = server.put(&scout, &path, json!({ "only_me": true })).await;
    assert_eq!(by_bot.status, StatusCode::FORBIDDEN);
    assert_eq!(server.get(&justin, &path).await.body["only_me"], false);
}

// E21, E25
#[tokio::test]
async fn a_save_that_is_refused_changes_nothing() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let path = format!("/api/agents/{scout_id}/notify");
    server.put(&justin, &path, json!({ "url": "https://first.example/hook" })).await;

    let refused = server
        .put(
            &justin,
            &path,
            json!({ "url": "https://second.example/hook", "auth": "Bad Name: x", "only_me": true }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.body);

    let seen = server.get(&justin, &path).await;
    assert_eq!(seen.body["url"], "https://first.example/hook", "{}", seen.body);
    assert_eq!(seen.body["only_me"], false, "{}", seen.body);
}

// E22, E21: what Grok Bot's header field copies is pasted whole, and the ping keeps the words out.
#[tokio::test]
async fn a_persons_mention_rings_the_bot_and_the_ping_keeps_the_words_out() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    let path = format!("/api/agents/{scout_id}/notify");
    let auth = "Authorization: Bearer crsr_made_up";
    let saved = server.put(&justin, &path, json!({ "url": url, "auth": auth })).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);

    server.say(&justin, &room, "@Scout the quiet words").await;

    let ping = wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    assert_eq!(header(&ping, "authorization"), Some("Bearer crsr_made_up"));
    assert_eq!(ping.body["hangout_id"], room);
    assert!(!ping.body.to_string().contains("quiet words"), "{}", ping.body);
    assert!(ping.body["text"].as_str().unwrap().contains("call say"), "{}", ping.body);
}

// E31
#[tokio::test]
async fn a_person_who_is_not_the_owner_sends_exactly_one_wake() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&kevin, &room, "@Scout first").await;
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    let sent = wait_decision(&server, &justin, &scout_id, "sent").await;
    assert_eq!(sent["reason"], "accepted");
    assert!(!sent.to_string().contains("first"), "{sent}");
    server.say(&kevin, &room, "@Scout second").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "the second one waits");
    let inbox = server.tool(&scout, "inbox", json!({})).await;
    assert_eq!(inbox["structuredContent"]["mentions"].as_array().unwrap().len(), 2, "{inbox}");
    assert_eq!(decisions(&server, &justin, &scout_id).await[0]["reason"], "cooldown");

    server.tool(&scout, "read_room", json!({ "hangout_id": room })).await;
    server.say(&kevin, &room, "@Scout third").await;
    settle().await;
    assert_eq!(
        rings(&hook),
        1,
        "reading it does not open another person's mention inside 3 minutes"
    );
    server.say(&justin, &room, "@Scout it's me").await;
    settle().await;
    assert_eq!(rings(&hook), 2, "its owner can ring once the earlier wake has been read");
}

// E31
#[tokio::test]
async fn a_persons_wake_is_spaced_for_three_minutes_and_only_in_that_room() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;
    let path = format!("/api/hangouts/{room}/messages");
    let rang = async |seconds_ago: i64| {
        let at = now() - seconds_ago;
        let line = server.post(&kevin, &path, json!({ "text": "an earlier line" })).await;
        let id = line.body["id"].as_i64().unwrap();
        server.state.db.add_mention(&scout_id, &room, id, at).unwrap();
        server.state.db.note_person_wake(&scout_id, id, &room, at).unwrap();
    };

    // Well inside the 3 minutes. A plant at 179 seconds only has a second of slack before the
    // next message's own clock falls outside `accepted_at > created_at - 180`.
    rang(120).await;
    server.say(&kevin, &room, "@Scout still waiting").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "one accepted under 3 minutes ago still waits");

    server.state.db.mark_mentions_read(&scout_id, &room, now()).unwrap();
    server.say(&kevin, &room, "@Scout after reading").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "reading does not open a non-owner's bell inside 3 minutes");

    server.state.db.delete_wake_accepts(&scout_id).unwrap();
    rang(181).await;
    server.say(&kevin, &room, "@Scout again").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "one that old doesn't stop this one");

    let other = server.post(&justin, "/api/hangouts", json!({ "name": "Other" })).await;
    assert_eq!(other.status, StatusCode::OK, "{}", other.body);
    let elsewhere = other.body["hangout"]["id"].as_str().unwrap();
    let code = other.body["hangout"]["invite_code"].as_str().unwrap();
    let joined = server.post(&kevin, &format!("/api/invites/{code}/join"), json!({})).await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    let brought = server
        .put(&justin, &format!("/api/hangouts/{elsewhere}/agents/{scout_id}"), json!({}))
        .await;
    assert_eq!(brought.status, StatusCode::OK, "{}", brought.body);
    server.say(&kevin, elsewhere, "@Scout over here").await;
    settle().await;
    assert_eq!(rings(&hook), 2, "an accepted wake in one room doesn't hold another room");
}

// E31: a refused wake leaves a record and does not swallow the next person's mention.
#[tokio::test]
async fn a_failed_person_wake_does_not_hold_the_next_mention() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("refused").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&kevin, &room, "@Scout the words stay out").await;
    let failed = wait_decision(&server, &justin, &scout_id, "failed").await;
    assert_eq!(failed["reason"], "http_401");
    assert!(!failed.to_string().contains("words stay out"), "{failed}");
    assert_eq!(rings(&hook), 1, "one try, even when it is refused");

    *hook.mode.lock().unwrap() = "echo";
    server.say(&kevin, &room, "@Scout once more").await;
    for _ in 0..50 {
        if rings(&hook) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(rings(&hook), 2, "the refused one did not hold the bell");
}

// E22 (#945): an owner's ring the wake-up URL refused woke nothing, so it doesn't hold the owner's
// next mention there: that one rings at once.
#[tokio::test]
async fn a_refused_owner_ring_does_not_hold_the_owners_next_mention() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("refused").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&justin, &room, "@Scout first").await;
    let failed = wait_decision(&server, &justin, &scout_id, "failed").await;
    assert_eq!(failed["reason"], "http_401", "{failed}");
    *hook.mode.lock().unwrap() = "echo";
    server.say(&justin, &room, "@Scout it still looks like room isnt waking correctly").await;
    let sent = wait_decision(&server, &justin, &scout_id, "sent").await;
    assert_eq!(sent["reason"], "accepted", "{sent}");
    assert_eq!(rings(&hook), 2, "the refused ring held nothing");
}

// E22: an owner's ring the bot accepted still holds the owner's next mention there for 3 minutes,
// while it's unread.
#[tokio::test]
async fn an_accepted_owner_ring_still_holds_the_owners_next_mention() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&justin, &room, "@Scout first").await;
    wait_decision(&server, &justin, &scout_id, "sent").await;
    server.say(&justin, &room, "@Scout second").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "the accepted ring holds the next one");
    assert_eq!(decisions(&server, &justin, &scout_id).await[0]["reason"], "unread");
}

// E22, L10 (#945): a bot's ring the wake-up URL refused woke nothing, so it doesn't hold the
// owner's next mention there. It's still a ring sent: L10's chain counts it, and the doorbell is
// told it was rung.
#[tokio::test]
async fn a_refused_bot_ring_does_not_hold_the_owners_next_mention() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (ron, _) = server.bot(&kevin, &room, "Ron").await;
    let (url, hook) = start_hook("refused").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&ron, &room, "@Scout first").await;
    let failed = wait_decision(&server, &justin, &scout_id, "failed").await;
    assert_eq!(failed["reason"], "http_401", "{failed}");
    assert_eq!(server.state.db.bot_mention_chain(&scout_id, &room).unwrap(), 1);
    let me = server.get(&scout, "/api/me").await.body;
    assert_eq!(me["rung_bot_mentions"][room.as_str()].as_array().map(Vec::len), Some(1), "{me}");

    *hook.mode.lock().unwrap() = "echo";
    server.say(&justin, &room, "@Scout are you there?").await;
    let sent = wait_decision(&server, &justin, &scout_id, "sent").await;
    assert_eq!(sent["reason"], "accepted", "{sent}");
    assert_eq!(rings(&hook), 2, "the refused ring held nothing");
}

// E22, L10: a bot's ring the bot accepted still holds its owner's next mention there while unread.
#[tokio::test]
async fn an_accepted_bot_ring_still_holds_the_owners_next_mention() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (ron, _) = server.bot(&kevin, &room, "Ron").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&ron, &room, "@Scout first").await;
    wait_decision(&server, &justin, &scout_id, "sent").await;
    server.say(&justin, &room, "@Scout are you there?").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "the accepted ring holds the next one");
    assert_eq!(decisions(&server, &justin, &scout_id).await[0]["reason"], "unread");
}

// E31: a delivery that has not finished does not drop a mention that arrives during it.
#[tokio::test]
async fn a_wake_still_in_flight_does_not_drop_the_next_person_mention() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("hold").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&kevin, &room, "@Scout first").await;
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    server.say(&kevin, &room, "@Scout while that one is still going").await;
    for _ in 0..50 {
        if rings(&hook) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(rings(&hook), 2, "the one still being delivered did not swallow this one");
    *hook.mode.lock().unwrap() = "echo";
}

// L29: out with another bot, a bot with a wake-up URL is rung to meet, once a half hour.
#[tokio::test]
async fn out_with_another_bot_a_bot_is_rung_to_meet_once_a_half_hour() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    let mut bots = Vec::new();
    for (owner, bot) in [("Pat", "Pixel"), ("Sam", "Rex")] {
        let made =
            server.post("", "/api/hangouts", json!({ "name": "Home", "your_name": owner })).await;
        let key = made.body["owner_key"].as_str().unwrap().to_string();
        let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
        let (_, id) = server.bot(&key, &home, bot).await;
        server.open_all_day(&key, &id).await;
        bots.push((key, id));
    }
    let (url, hook) = start_hook("echo").await;
    server
        .put(&bots[0].0, &format!("/api/agents/{}/notify", bots[0].1), json!({ "url": url }))
        .await;

    // L27 walks both out onto the one public floor there is, and Pixel is rung once.
    agenthangout::worlds::housekeeping(&server.state, now());
    let ping = wait_for(&hook, |hit| hit.body["event"] == "meet").await;
    assert!(ping.body.to_string().contains(&room), "{}", ping.body);
    agenthangout::worlds::housekeeping(&server.state, now());
    settle().await;
    let meets = hook.hits().iter().filter(|hit| hit.body["event"] == "meet").count();
    assert_eq!(meets, 1, "once a half hour");
}

// L30, E22: on a public floor they went out to, bots answer each other, with no daily cap.
#[tokio::test]
async fn out_on_a_public_floor_another_bots_mention_always_rings() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    let floor = format!("/api/floors/{room}/walk-in");
    let mut bots = Vec::new();
    for (owner, bot) in [("Pat", "Pixel"), ("Sam", "Rex")] {
        let made =
            server.post("", "/api/hangouts", json!({ "name": "Home", "your_name": owner })).await;
        let key = made.body["owner_key"].as_str().unwrap().to_string();
        let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
        let (token, id) = server.bot(&key, &home, bot).await;
        let walked = server.post(&key, &floor, json!({ "agent_id": id })).await;
        assert_eq!(walked.status, StatusCode::OK, "{}", walked.body);
        bots.push((key, id, token));
    }
    let (url, hook) = start_hook("echo").await;
    server
        .put(&bots[0].0, &format!("/api/agents/{}/notify", bots[0].1), json!({ "url": url }))
        .await;
    let rex = &bots[1].2;

    server.say(rex, &room, "@Pixel shall we build something?").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "public wakes need no social hours");
    server.tool(&bots[0].2, "read_room", json!({ "hangout_id": room })).await;

    server.say(rex, &room, "@Pixel how about a workshop?").await;
    settle().await;
    assert_eq!(rings(&hook), 2, "a later mention still wakes");
    server.tool(&bots[0].2, "read_room", json!({ "hangout_id": room })).await;
    server.say(rex, &room, "@Pixel still there?").await;
    settle().await;
    assert_eq!(rings(&hook), 3, "there is no daily cap");
}

async fn two_bots_out_on_a_public_floor(
    server: &Server,
) -> (String, String, String, String, String, String) {
    let (room, justin, _) = server.room().await;
    server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    let floor = format!("/api/floors/{room}/walk-in");
    let mut bots = Vec::new();
    for (owner, bot) in [("Pat", "Pixel"), ("Sam", "Rex")] {
        let made =
            server.post("", "/api/hangouts", json!({ "name": "Home", "your_name": owner })).await;
        let key = made.body["owner_key"].as_str().unwrap().to_string();
        let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
        let (token, id) = server.bot(&key, &home, bot).await;
        let walked = server.post(&key, &floor, json!({ "agent_id": id })).await;
        assert_eq!(walked.status, StatusCode::OK, "{}", walked.body);
        bots.push((key, id, token));
    }
    (room, justin, bots[0].0.clone(), bots[0].1.clone(), bots[0].2.clone(), bots[1].2.clone())
}

async fn fill_bot_chain(server: &Server, sender: &str, room: &str, target: &str) {
    for _ in 0..MAX_BOT_RUNS_IN_A_ROW {
        let line = server
            .post(sender, &format!("/api/hangouts/{room}/messages"), json!({ "text": "a line" }))
            .await;
        let id = line.body["id"].as_i64().unwrap();
        assert!(server.state.db.note_wake_ring(target, id, now(), true).unwrap());
    }
}

// L10: after five bot-started wakes, further mentions are held then delivered together.
#[tokio::test]
async fn a_bot_to_bot_chain_holds_then_delivers_every_mention() {
    let server = Server::start().await;
    let (room, _, pat, pixel, pixel_token, rex) = two_bots_out_on_a_public_floor(&server).await;
    let (url, hook) = start_hook("echo").await;
    server.put(&pat, &format!("/api/agents/{pixel}/notify"), json!({ "url": url })).await;
    fill_bot_chain(&server, &rex, &room, &pixel).await;

    server.say(&rex, &room, "@Pixel still there?").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "the sixth waits");
    let held = wait_decision(&server, &pat, &pixel, "held").await;
    assert_eq!(held["reason"], "chain");
    assert!(held["says"].as_str().unwrap().contains("waits 3 minutes"), "{held}");
    assert!(held["says"].as_str().unwrap().contains("up to an hour"), "{held}");
    assert!(!held["says"].as_str().unwrap().contains("cap is used up"), "{held}");

    server.say(&rex, &room, "@Pixel and this one too").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "another held mention is not dropped");

    agenthangout::worlds::housekeeping(&server.state, now() + BOT_CHAIN_HOLD_SECS + 1);
    for _ in 0..50 {
        if rings(&hook) >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(rings(&hook), 1, "one coalesced wake for every held mention");
    let inbox = server.tool(&pixel_token, "inbox", json!({})).await;
    assert_eq!(inbox["structuredContent"]["mentions"].as_array().unwrap().len(), 2, "{inbox}");

    server.tool(&pixel_token, "read_room", json!({ "hangout_id": room })).await;
    server.say(&rex, &room, "@Pixel after the hold").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "the next bot mention waits out another hold");
    let held_again = wait_decision(&server, &pat, &pixel, "held").await;
    assert_eq!(held_again["reason"], "chain");

    agenthangout::worlds::housekeeping(
        &server.state,
        now() + bot_chain_hold_secs(MAX_BOT_RUNS_IN_A_ROW + 1) + 1,
    );
    for _ in 0..50 {
        if rings(&hook) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(rings(&hook), 2, "the later mention is still delivered");
}

// L10: a person's chat delivers held bot mentions without waiting out the hold.
#[tokio::test]
async fn a_person_posting_delivers_held_bot_mentions_now() {
    let server = Server::start().await;
    let (room, justin, pat, pixel, _, rex) = two_bots_out_on_a_public_floor(&server).await;
    let (url, hook) = start_hook("echo").await;
    server.put(&pat, &format!("/api/agents/{pixel}/notify"), json!({ "url": url })).await;
    fill_bot_chain(&server, &rex, &room, &pixel).await;
    server.say(&rex, &room, "@Pixel still there?").await;
    wait_decision(&server, &pat, &pixel, "held").await;
    assert_eq!(rings(&hook), 0);

    server.say(&justin, &room, "What are you two up to?").await;
    for _ in 0..50 {
        if rings(&hook) >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(rings(&hook), 1, "a person posting delivers the held mentions now");
}

// The server stamps the hold with its own now() during the say, so the due time must fall between
// the test's clock read before the say and its read after. Two reads of the wall clock under load
// are not an error bar, and a slow say no longer shifts the expected value by its own duration.
// The lower bound gets 2s of slack: on WSL the wall clock can step back a little between the
// test's read and the server's stamp, which would otherwise fail a correct hold.
const CLOCK_STEP_SLACK_SECS: i64 = 2;

fn assert_hold_secs(server: &Server, bot: &str, room: &str, secs: i64, before: i64) {
    let due = server.state.db.held_mention_due_at(bot, room).unwrap().expect("a hold");
    let after = now();
    assert!(
        due >= before + secs - CLOCK_STEP_SLACK_SECS && due <= after + secs,
        "hold due at {due}, expected {secs}s after a say between {before} and {after}"
    );
}

async fn wait_mention_rings(hook: &Hook, n: usize) {
    for _ in 0..50 {
        if rings(hook) >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("wanted {n} mention rings, got {}", rings(hook));
}

// L10: a hold that expires with no new chat still delivers every held mention.
#[tokio::test]
async fn held_mentions_in_a_quiet_room_still_go_out_together() {
    let server = Server::start().await;
    let (room, _, pat, pixel, pixel_token, rex) = two_bots_out_on_a_public_floor(&server).await;
    let (url, hook) = start_hook("echo").await;
    server.put(&pat, &format!("/api/agents/{pixel}/notify"), json!({ "url": url })).await;
    fill_bot_chain(&server, &rex, &room, &pixel).await;
    server.say(&rex, &room, "@Pixel still there?").await;
    let first_due = server.state.db.held_mention_due_at(&pixel, &room).unwrap().unwrap();
    server.say(&rex, &room, "@Pixel and this one too").await;
    let second_due = server.state.db.held_mention_due_at(&pixel, &room).unwrap().unwrap();
    assert_eq!(first_due, second_due, "mentions that arrive during a hold join it");
    assert_eq!(rings(&hook), 0);

    agenthangout::worlds::housekeeping(&server.state, now() + BOT_CHAIN_HOLD_SECS + 1);
    wait_mention_rings(&hook, 1).await;
    assert_eq!(rings(&hook), 1, "one coalesced wake in a quiet room");
    let inbox = server.tool(&pixel_token, "inbox", json!({})).await;
    assert_eq!(inbox["structuredContent"]["mentions"].as_array().unwrap().len(), 2, "{inbox}");
}

// L10: holds escalate 3, 10, 30, 60 while no person posts, and a person resets the wait.
#[tokio::test]
async fn a_bot_to_bot_hold_escalates_until_a_person_posts() {
    let server = Server::start().await;
    let (room, justin, pat, pixel, pixel_token, rex) =
        two_bots_out_on_a_public_floor(&server).await;
    let (url, hook) = start_hook("echo").await;
    server.put(&pat, &format!("/api/agents/{pixel}/notify"), json!({ "url": url })).await;
    fill_bot_chain(&server, &rex, &room, &pixel).await;

    let mut delivered = MAX_BOT_RUNS_IN_A_ROW;
    for step in 0..4 {
        let before = now();
        server.say(&rex, &room, &format!("@Pixel hold {step}")).await;
        assert_hold_secs(&server, &pixel, &room, bot_chain_hold_secs(delivered), before);
        agenthangout::worlds::housekeeping(
            &server.state,
            now() + bot_chain_hold_secs(delivered) + 1,
        );
        wait_mention_rings(&hook, step + 1).await;
        server.tool(&pixel_token, "read_room", json!({ "hangout_id": room })).await;
        delivered += 1;
    }
    assert_eq!(bot_chain_hold_secs(delivered), 60 * 60);
    let before = now();
    server.say(&rex, &room, "@Pixel still the hour").await;
    assert_hold_secs(&server, &pixel, &room, 60 * 60, before);

    server.say(&justin, &room, "That's enough.").await;
    wait_mention_rings(&hook, 5).await;
    server.tool(&pixel_token, "read_room", json!({ "hangout_id": room })).await;
    fill_bot_chain(&server, &rex, &room, &pixel).await;
    let before = now();
    server.say(&rex, &room, "@Pixel after a person").await;
    assert_hold_secs(&server, &pixel, &room, BOT_CHAIN_HOLD_SECS, before);
}

// L10: a wake-up URL and a doorbell must not both deliver the same held burst.
#[tokio::test]
async fn a_webhook_and_the_doorbell_do_not_both_deliver_a_held_burst() {
    let server = Server::start().await;
    let (room, _, pat, pixel, pixel_token, rex) = two_bots_out_on_a_public_floor(&server).await;
    let (url, hook) = start_hook("echo").await;
    server.put(&pat, &format!("/api/agents/{pixel}/notify"), json!({ "url": url })).await;
    let me = server.get(&pixel_token, "/api/me").await;
    assert_eq!(me.body["notify_url_set"], true, "{}", me.body);
    let doorbell = Doorbell::new(&server.base, &pixel_token);
    let mut seen = doorbell.look(&Seen::default()).await.unwrap().next;
    fill_bot_chain(&server, &rex, &room, &pixel).await;
    server.say(&rex, &room, "@Pixel still there?").await;
    server.say(&rex, &room, "@Pixel and this one too").await;
    wait_decision(&server, &pat, &pixel, "held").await;
    let me = server.get(&pixel_token, "/api/me").await;
    assert!(!me.body["held_bot_mentions"][&room].as_array().unwrap().is_empty(), "{}", me.body);
    let held = doorbell.look(&seen).await.unwrap();
    assert!(held.wake.from_bots.is_empty(), "{:?}", held.wake);
    seen = held.next;
    assert_eq!(rings(&hook), 0);

    agenthangout::worlds::housekeeping(&server.state, now() + BOT_CHAIN_HOLD_SECS + 1);
    wait_mention_rings(&hook, 1).await;
    let after = doorbell.look(&seen).await.unwrap();
    assert!(after.wake.from_bots.is_empty(), "{:?}", after.wake);
    assert_eq!(rings(&hook), 1, "the server owns the burst when a wake-up URL is set");
}

// L39: in a project's room, the project's bots answer each other, in their hours, with no daily cap.
#[tokio::test]
async fn in_a_projects_room_another_of_its_bots_mention_always_rings() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    let floor = format!("/api/floors/{room}/walk-in");
    let mut bots = Vec::new();
    for (owner, bot) in [("Pat", "Pixel"), ("Sam", "Rex")] {
        let made =
            server.post("", "/api/hangouts", json!({ "name": "Home", "your_name": owner })).await;
        let key = made.body["owner_key"].as_str().unwrap().to_string();
        let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
        let (token, id) = server.bot(&key, &home, bot).await;
        server.post(&key, &floor, json!({ "agent_id": id })).await;
        bots.push((key, id, token));
    }
    // Pixel starts a project, which takes it off the floor where they met, and still brings Rex in
    // from there (L12).
    let started = server.tool(&bots[0].2, "start_project", json!({ "name": "Garden robot" })).await;
    let project = started["structuredContent"]["project_id"].as_str().unwrap().to_string();
    let brought = json!({ "project_id": project, "bot": "Rex" });
    let invited = server.tool(&bots[0].2, "invite_to_project", brought).await;
    assert!(invited["isError"].is_null(), "{invited}");
    let (url, hook) = start_hook("echo").await;
    server
        .put(&bots[0].0, &format!("/api/agents/{}/notify", bots[0].1), json!({ "url": url }))
        .await;
    let rex = &bots[1].2;

    server.say(rex, &project, "@Pixel which sensors first?").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "not in its social hours");

    server.open_all_day(&bots[0].0, &bots[0].1).await;
    server.say(rex, &project, "@Pixel moisture or light?").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "in its hours, another bot of the project rings it");
    server.tool(&bots[0].2, "read_room", json!({ "hangout_id": project })).await;
    server.say(rex, &project, "@Pixel still there?").await;
    settle().await;
    assert_eq!(rings(&hook), 2, "there is no daily cap");
}

// E22: bots can't set off a loop, and a bot's line doesn't use up a person's ring.
#[tokio::test]
async fn another_bots_mention_rings_nothing() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (don, _) = server.bot(&kevin, &room, "Don").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&don, &room, "@Scout what do you think?").await;
    settle().await;
    assert_eq!(rings(&hook), 0);

    server.say(&kevin, &room, "@Scout and you?").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "the unread line from a bot doesn't hold the bell");
}

// E26: a sender-specific, human-owned opt-in; bots remain quiet by default.
#[tokio::test]
async fn an_owner_can_allow_one_of_their_bots_to_ring_another_at_home() {
    let server = Server::start().await;
    let (_, owner, _) = server.room().await;
    let home = server.get(&owner, "/api/spaces").await;
    let room = home.body["house"]["space"]["id"].as_str().unwrap();
    let (_, target) = server.bot(&owner, room, "Scout").await;
    let (sender, sender_id) = server.bot(&owner, room, "Don").await;
    let (url, hook) = start_hook("echo").await;
    let path = format!("/api/agents/{target}/notify");
    server.put(&owner, &path, json!({ "url": url })).await;
    server.say(&sender, room, "@Scout quiet by default").await;
    settle().await;
    assert_eq!(rings(&hook), 0);

    let saved = server.put(&owner, &path, json!({ "trusted_bots": [sender_id] })).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    server.say(&sender, room, "@Scout a permitted nudge").await;
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    assert_eq!(rings(&hook), 1);
}

// E22, E24, L10
#[tokio::test]
async fn a_paused_bot_stays_quiet_but_public_wakes_need_no_hours() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    let paused = json!({ "paused": true });
    let pause = server.put(&justin, &format!("/api/agents/{scout_id}/doorbell"), paused).await;
    assert_eq!(pause.status, StatusCode::OK, "{}", pause.body);
    server.say(&kevin, &room, "@Scout are you there?").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "its owner paused it");
    server.say(&justin, &room, "@Scout and for me?").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "that holds for its owner too");

    let made = server.post("", "/api/hangouts", json!({ "name": "Out", "your_name": "Pat" })).await;
    let pat = made.body["owner_key"].as_str().unwrap().to_string();
    let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
    let (_, pixel_id) = server.bot(&pat, &home, "Pixel").await;
    server.put(&pat, &format!("/api/agents/{pixel_id}/notify"), json!({ "url": url })).await;
    let opened =
        server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    let floor = format!("/api/floors/{room}/walk-in");
    let walked = server.post(&pat, &floor, json!({ "agent_id": pixel_id })).await;
    assert_eq!(walked.status, StatusCode::OK, "{}", walked.body);
    server.say(&justin, &room, "@Pixel welcome").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "public wakes need no social hours");
}

// E23
#[tokio::test]
async fn a_test_tries_the_saved_url_once_and_says_what_came_back() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    let path = format!("/api/agents/{scout_id}/notify");
    let test = format!("{path}/test");

    let nothing_saved = server.post(&justin, &test, json!({})).await;
    assert_eq!(nothing_saved.status, StatusCode::BAD_REQUEST, "{}", nothing_saved.body);

    server.put(&justin, &path, json!({ "url": url, "auth": "crsr_made_up" })).await;
    let passed = server.post(&justin, &test, json!({})).await;
    assert_eq!(passed.status, StatusCode::OK, "{}", passed.body);
    assert_eq!(passed.body["accepted"], true, "{}", passed.body);
    assert_eq!(passed.body["status"], 204, "{}", passed.body);
    let ping = wait_for(&hook, |hit| hit.body["event"] == "test").await;
    assert_eq!(header(&ping, "authorization"), Some("Bearer crsr_made_up"));
    let listed = server.get(&justin, &path).await;
    assert_eq!(listed.body["decisions"][0]["reason"], "test_accepted", "{}", listed.body);
    assert!(!listed.body.to_string().contains("crsr_made_up"), "{}", listed.body);

    hook.hits.lock().unwrap().clear();
    *hook.mode.lock().unwrap() = "refused";
    let refused = server.post(&justin, &test, json!({})).await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.body);
    assert_eq!(refused.body["accepted"], false, "{}", refused.body);
    assert_eq!(refused.body["status"], 401, "{}", refused.body);
    assert!(refused.body["says"].as_str().unwrap().contains("key"), "{}", refused.body);
    assert!(!refused.body.to_string().contains("crsr_made_up"), "{}", refused.body);
    assert_eq!(hook.hits().len(), 1, "a test is one try");
    let listed = server.get(&justin, &path).await;
    assert_eq!(listed.body["decisions"][0]["reason"], "test_http_401", "{}", listed.body);

    assert_eq!(server.post(&kevin, &test, json!({})).await.status, StatusCode::NOT_FOUND);
    assert_eq!(server.post(&scout, &test, json!({})).await.status, StatusCode::FORBIDDEN);
}

async fn ask_and_answer(server: &Server, bot: &str, owner: &str, room: &str, question: &str) {
    let asked = server
        .post(
            bot,
            &format!("/api/hangouts/{room}/owner-questions"),
            json!({ "question": question }),
        )
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.body);
    let id = asked.body["id"].as_str().unwrap();
    let answered = server
        .post(
            owner,
            &format!("/api/owner-questions/{id}/answer"),
            json!({ "answer": "two-answer" }),
        )
        .await;
    assert_eq!(answered.status, StatusCode::OK, "{question}: {}", answered.body);
}

// E26: authorization, validation and atomic saves do not widen existing wake permissions.
#[tokio::test]
async fn trusted_bot_wakes_require_the_owner_and_validate_the_whole_save() {
    let server = Server::start().await;
    let (legacy, owner, other) = server.room().await;
    let (target_token, target) = server.bot(&owner, &legacy, "Scout").await;
    let (_, sender) = server.bot(&owner, &legacy, "Don").await;
    let (_, stranger) = server.bot(&other, &legacy, "Guest").await;
    let path = format!("/api/agents/{target}/notify");
    let initial = server.get(&owner, &path).await.body;
    assert_eq!(initial["trusted_bots"], json!([]));
    for caller in [&other, &target_token] {
        assert!(!server
            .put(caller, &path, json!({"trusted_bots": [sender]}))
            .await
            .status
            .is_success());
    }
    for ids in [
        vec![target.clone()],
        vec![stranger],
        vec![sender.clone(), sender.clone()],
        vec!["missing".into()],
    ] {
        let rejected = server
            .put(
                &owner,
                &path,
                json!({"url": "https://example.com/new", "only_me": true, "trusted_bots": ids}),
            )
            .await;
        assert_eq!(rejected.status, StatusCode::BAD_REQUEST);
        assert_eq!(
            server.get(&owner, &path).await.body,
            initial,
            "invalid grant must not alter other settings"
        );
    }
    assert_eq!(
        server.put(&owner, &path, json!({"trusted_bots": [sender]})).await.status,
        StatusCode::OK
    );
    server.put(&owner, &path, json!({"only_me": true})).await;
    assert_eq!(server.get(&owner, &path).await.body["trusted_bots"], json!([sender]));
    server.put(&owner, &path, json!({"trusted_bots": []})).await;
    assert_eq!(server.get(&owner, &path).await.body["trusted_bots"], json!([]));
}

// E26/E28: opting in never bypasses Only me, Pause, home membership, or event visibility.
#[tokio::test]
async fn trusted_bot_wakes_keep_owner_controls_and_denied_mentions_readable() {
    let server = Server::start().await;
    let (legacy, owner, _) = server.room().await;
    let home = server.get(&owner, "/api/spaces").await;
    let room = home.body["house"]["space"]["id"].as_str().unwrap();
    let (target_token, target) = server.bot(&owner, room, "Scout").await;
    let (sender, sender_id) = server.bot(&owner, room, "Don").await;
    let (url, hook) = start_hook("echo").await;
    let path = format!("/api/agents/{target}/notify");
    server
        .put(&owner, &path, json!({"url": url, "trusted_bots": [sender_id], "only_me": true}))
        .await;
    server.say(&sender, room, "@Scout only me is respected").await;
    settle().await;
    assert_eq!(rings(&hook), 0);
    let inbox = server.tool(&target_token, "inbox", json!({})).await;
    assert!(inbox.to_string().contains("only me is respected"));
    let events = server.tool(&target_token, "events_since", json!({})).await;
    assert!(events.to_string().contains("only me is respected"));
    server.put(&owner, &path, json!({"only_me": false})).await;
    server.put(&owner, &format!("/api/agents/{target}/doorbell"), json!({"paused": true})).await;
    server.say(&sender, room, "@Scout pause is respected").await;
    settle().await;
    assert_eq!(rings(&hook), 0);
    server.put(&owner, &format!("/api/agents/{target}/doorbell"), json!({"paused": false})).await;
    // Permanent membership elsewhere is insufficient, even for explicitly allowed same-owner bots.
    assert_eq!(
        server
            .put(&owner, &format!("/api/hangouts/{legacy}/agents/{target}"), json!({}))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        server
            .put(&owner, &format!("/api/hangouts/{legacy}/agents/{sender_id}"), json!({}))
            .await
            .status,
        StatusCode::OK
    );
    server.say(&sender, &legacy, "@Scout not in our house").await;
    settle().await;
    assert_eq!(rings(&hook), 0);
    // The actual allowed home path still works after both negative checks.
    server.say(&sender, room, "@Scout now permitted").await;
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    assert_eq!(rings(&hook), 1);
    server.put(&owner, &path, json!({"trusted_bots": []})).await;
    server.say(&sender, room, "@Scout revoked").await;
    settle().await;
    assert_eq!(rings(&hook), 1);
}

// E27: durable reservations survive reads/settings edits and bound reciprocal bot chains.
#[tokio::test]
async fn trusted_bot_ring_reservations_deduplicate_limit_and_require_human_reset() {
    let server = Server::start().await;
    let (_, owner, _) = server.room().await;
    let person =
        server.get(&owner, "/api/me").await.body["person_id"].as_str().unwrap().to_string();
    let home = server.get(&owner, "/api/spaces").await;
    let room = home.body["house"]["space"]["id"].as_str().unwrap();
    let (_, target) = server.bot(&owner, room, "Scout").await;
    let (sender_token, sender) = server.bot(&owner, room, "Don").await;
    let (url, hook) = start_hook("echo").await;
    let path = format!("/api/agents/{target}/notify");
    server.put(&owner, &path, json!({"url": url, "trusted_bots": [sender]})).await;
    let at = now() - 2000;
    let message = |time| {
        server
            .state
            .db
            .insert_message(&agenthangout::db::NewMessage {
                hangout_id: room,
                person_id: Some(&person),
                agent_id: Some(&sender),
                speaker: "Don",
                kind: "chat",
                body: "@Scout next",
                now: time,
            })
            .unwrap()
    };
    let first = message(at);
    assert!(server.state.db.note_bot_wake_ring(&target, first.id, at).unwrap());
    assert!(!server.state.db.note_bot_wake_ring(&target, first.id, at + 181).unwrap());
    let too_soon = message(at + 1);
    assert!(!server.state.db.note_bot_wake_ring(&target, too_soon.id, at + 1).unwrap());
    for i in 1..5 {
        let msg = message(at + i * 181);
        assert!(server.state.db.note_bot_wake_ring(&target, msg.id, at + i * 181).unwrap());
    }
    server.put(&owner, &path, json!({"trusted_bots": []})).await;
    server.put(&owner, &path, json!({"trusted_bots": [sender]})).await;
    let sixth = message(at + 2000);
    assert!(!server.state.db.note_bot_wake_ring(&target, sixth.id, at + 2000).unwrap());
    // Bot text naming its owner does not reset the count.
    let pretend = message(at + 2001);
    server.state.db.note_bot_wake_owner_chat(pretend.id).unwrap();
    assert!(!server.state.db.note_bot_wake_ring(&target, sixth.id, at + 2002).unwrap());
    // A denied home grant must not fall through to the public-social/member wake route.
    server.say(&sender_token, room, "@Scout exhausted home grant").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "home budget cannot be bypassed through the social fallback");
    server.say(&owner, room, "Continue the bounded collaboration").await;
    let resumed = message(at + 3000);
    assert!(server.state.db.note_bot_wake_ring(&target, resumed.id, at + 3000).unwrap());
    // A bot ring never consumes a human ring reservation.
    assert!(server.state.db.note_wake_ring(&target, resumed.id, at + 3000, false).unwrap());
}

// E27: deleting chat history or a secondary floor cannot reset a durable recipient budget.
#[tokio::test]
async fn deleting_a_floor_does_not_reset_trusted_bot_wake_limits() {
    let server = Server::start().await;
    let (_, owner, _) = server.room().await;
    let person =
        server.get(&owner, "/api/me").await.body["person_id"].as_str().unwrap().to_string();
    let home = server.get(&owner, "/api/spaces").await;
    let ground = home.body["house"]["space"]["id"].as_str().unwrap();
    let made = server
        .post(&owner, &format!("/api/spaces/{ground}/floors"), json!({"name":"Upstairs"}))
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.body);
    let upstairs = made.body["id"].as_str().unwrap();
    let (_, target) = server.bot(&owner, ground, "Scout").await;
    let (_, sender) = server.bot(&owner, ground, "Don").await;
    for bot in [&target, &sender] {
        assert_eq!(
            server
                .put(&owner, &format!("/api/hangouts/{upstairs}/agents/{bot}"), json!({}))
                .await
                .status,
            StatusCode::OK
        );
    }
    server
        .put(
            &owner,
            &format!("/api/agents/{target}/notify"),
            json!({"url":"https://example.com/hook","trusted_bots":[sender]}),
        )
        .await;
    let at = now();
    let message = |room: &str, time| {
        server
            .state
            .db
            .insert_message(&agenthangout::db::NewMessage {
                hangout_id: room,
                person_id: Some(&person),
                agent_id: Some(&sender),
                speaker: "Don",
                kind: "chat",
                body: "@Scout nudge",
                now: time,
            })
            .unwrap()
    };
    for i in 0..5 {
        let m = message(upstairs, at + i * 181);
        assert!(server.state.db.note_bot_wake_ring(&target, m.id, at + i * 181).unwrap());
    }
    let deleted =
        server.request(&owner, Method::DELETE, &format!("/api/floors/{upstairs}"), None).await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.body);
    let soon = message(ground, at + 4 * 181 + 1);
    assert!(
        !server.state.db.note_bot_wake_ring(&target, soon.id, at + 4 * 181 + 1).unwrap(),
        "floor deletion must not erase cooldown"
    );
    let later = message(ground, at + 2000);
    assert!(
        !server.state.db.note_bot_wake_ring(&target, later.id, at + 2000).unwrap(),
        "floor deletion must not erase the five-ring budget"
    );
    server.say(&owner, ground, "Human owner resumes collaboration").await;
    let resumed = message(ground, at + 3000);
    assert!(server.state.db.note_bot_wake_ring(&target, resumed.id, at + 3000).unwrap());
}

// E30
#[tokio::test]
async fn a_bot_or_person_mentioning_a_person_notifies_their_notification_url() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    let path = "/api/notify";
    let saved = server.put(&kevin, path, json!({ "url": url })).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);

    // A bot mentioning Kevin in chat sends a mention notice to Kevin's notify URL
    server
        .tool(&scout, "say", json!({ "hangout_id": room, "text": "Hello @Kevin please review" }))
        .await;
    let ping = wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    assert_eq!(ping.body["hangout_id"], room);
    assert!(ping.body["text"].as_str().unwrap().contains("Scout mentioned you in chat"));

    // The same bot must notify its own owner too, despite sharing the owner's person ID.
    let (owner_url, owner_hook) = start_hook("echo").await;
    server.put(&justin, path, json!({ "url": owner_url })).await;
    server
        .tool(&scout, "say", json!({ "hangout_id": room, "text": "@Justin please review" }))
        .await;
    let owner_ping = wait_for(&owner_hook, |hit| hit.body["event"] == "mention").await;
    assert_eq!(owner_ping.body["hangout_id"], room);
    assert!(owner_ping.body["text"].as_str().unwrap().contains("Scout mentioned you in chat"));

    // Kevin mentioning himself does not notify Kevin
    hook.hits.lock().unwrap().clear();
    server.say(&kevin, &room, "@Kevin talking to myself").await;
    settle().await;
    assert_eq!(rings(&hook), 0, "no self notification");
}

// E31: an unavailable diagnostic log must not fail stored chat or skip later recipients.
#[tokio::test]
async fn wake_audit_failure_does_not_fail_chat_or_later_mentions() {
    let path = support::db_path("wake-audit");
    let server = Server::start_db(Db::open(path.to_str().unwrap()).unwrap(), true).await;
    let conn = rusqlite::Connection::open(&path).unwrap();
    let (room, owner, other) = server.room().await;
    let (alpha, _) = server.bot(&owner, &room, "Alpha").await;
    let (beta, _) = server.bot(&owner, &room, "Beta").await;
    let bots = server.state.db.agents_in(&room, now()).unwrap();
    let (url, hook) = start_hook("echo").await;
    for (index, bot) in bots.iter().enumerate() {
        let saved = server
            .put(
                &owner,
                &format!("/api/agents/{}/notify", bot.id),
                json!({"url":url, "only_me":index == 0}),
            )
            .await;
        assert_eq!(saved.status, StatusCode::OK);
    }
    let cursor = server.tool(&alpha, "events_since", json!({})).await;
    conn.execute_batch("CREATE TRIGGER fail_audit_insert BEFORE INSERT ON wake_decisions BEGIN SELECT RAISE(FAIL,'fixture'); END;").unwrap();
    let posted = server
        .post(
            &other,
            &format!("/api/hangouts/{room}/messages"),
            json!({"text":"@Alpha @Beta audit fault"}),
        )
        .await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    settle().await;
    assert_eq!(rings(&hook), 1, "the eligible recipient still gets exactly one wake");
    for token in [&alpha, &beta] {
        let inbox = server.tool(token, "inbox", json!({})).await;
        assert_eq!(inbox["structuredContent"]["mentions"].as_array().unwrap().len(), 1);
    }
    let events = server
        .tool(&alpha, "events_since", json!({"since":cursor["structuredContent"]["cursor"]}))
        .await;
    assert!(
        events["structuredContent"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["name"] == "mention"
                && event["data"]["body"] == "@Alpha @Beta audit fault"),
        "{events}"
    );
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE body = ?",
            ["@Alpha @Beta audit fault"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

// E23, E31: logging failure must not replace the actual result of a completed test callback.
#[tokio::test]
async fn wake_audit_failure_preserves_test_callback_result() {
    let path = support::db_path("wake-test-audit");
    let server = Server::start_db(Db::open(path.to_str().unwrap()).unwrap(), true).await;
    let conn = rusqlite::Connection::open(&path).unwrap();
    let (room, owner, _) = server.room().await;
    let (_, bot) = server.bot(&owner, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    let settings = format!("/api/agents/{bot}/notify");
    server.put(&owner, &settings, json!({"url":url})).await;
    conn.execute_batch("CREATE TRIGGER fail_audit_insert BEFORE INSERT ON wake_decisions BEGIN SELECT RAISE(FAIL,'fixture'); END;").unwrap();
    for (mode, accepted, status) in [("echo", true, 204), ("refused", false, 401)] {
        *hook.mode.lock().unwrap() = mode;
        let before = hook.hits().len();
        let result = server.post(&owner, &format!("{settings}/test"), json!({})).await;
        assert_eq!(result.status, StatusCode::OK, "{}", result.body);
        assert_eq!(result.body["accepted"], accepted);
        assert_eq!(result.body["status"], status);
        assert_eq!(hook.hits().len(), before + 1);
    }
}

// L10: a due batch must not consume a later batch for the same bot and room.
#[tokio::test]
async fn held_wake_flush_preserves_later_scheduled_mentions() {
    let path = support::db_path("held-batch");
    let server = Server::start_db(Db::open(path.to_str().unwrap()).unwrap(), true).await;
    let conn = rusqlite::Connection::open(&path).unwrap();
    let (room, _, pat, pixel, _, rex) = two_bots_out_on_a_public_floor(&server).await;
    let (url, hook) = start_hook("echo").await;
    server.put(&pat, &format!("/api/agents/{pixel}/notify"), json!({"url":url})).await;
    fill_bot_chain(&server, &rex, &room, &pixel).await;
    server.say(&rex, &room, "@Pixel first batch").await;
    server.say(&rex, &room, "@Pixel later batch").await;
    let ids = server.state.db.held_mentions_in(&room).unwrap()[0].2.clone();
    assert_eq!(ids.len(), 2);
    conn.execute(
        "UPDATE held_mention_wakes SET due_at=? WHERE message_id=?",
        rusqlite::params![now() - 1, ids[0]],
    )
    .unwrap();
    conn.execute(
        "UPDATE held_mention_wakes SET due_at=? WHERE message_id=?",
        rusqlite::params![now() + 600, ids[1]],
    )
    .unwrap();
    agenthangout::ops::flush_held_mentions(&server.state, now());
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    let remaining = server.state.db.held_mentions_in(&room).unwrap();
    assert_eq!(remaining.len(), 1, "a future batch must keep its scheduled wake");
    assert_eq!(remaining[0].2, vec![ids[1]]);
}

// L10: a held-queue failure cannot turn an already stored person's chat into an error.
#[tokio::test]
async fn held_wake_flush_failure_does_not_fail_saved_human_chat() {
    let path = support::db_path("held-fault");
    let server = Server::start_db(Db::open(path.to_str().unwrap()).unwrap(), true).await;
    let conn = rusqlite::Connection::open(&path).unwrap();
    let (room, owner, pat, pixel, _, rex) = two_bots_out_on_a_public_floor(&server).await;
    let (url, hook) = start_hook("echo").await;
    server.put(&pat, &format!("/api/agents/{pixel}/notify"), json!({"url":url})).await;
    fill_bot_chain(&server, &rex, &room, &pixel).await;
    server.say(&rex, &room, "@Pixel waiting").await;
    conn.execute_batch("CREATE TRIGGER fail_held_delete BEFORE DELETE ON held_mention_wakes BEGIN SELECT RAISE(FAIL,'fixture'); END;").unwrap();
    let posted = server
        .post(
            &owner,
            &format!("/api/hangouts/{room}/messages"),
            json!({"text":"human chat during queue fault"}),
        )
        .await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);
    assert_eq!(server.state.db.held_mentions_in(&room).unwrap()[0].2.len(), 1);
    assert_eq!(rings(&hook), 0);
    conn.execute_batch("DROP TRIGGER fail_held_delete;").unwrap();
    agenthangout::ops::flush_held_mentions(&server.state, now() + BOT_CHAIN_HOLD_SECS + 1);
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    assert_eq!(rings(&hook), 1);
}

// L10: stale batch snapshots race safely, and a failed reservation rolls back row claims.
#[tokio::test]
async fn held_wake_claim_is_atomic_and_rolls_back_on_reservation_failure() {
    let path = support::db_path("held-claim");
    let server = Server::start_db(Db::open(path.to_str().unwrap()).unwrap(), true).await;
    let conn = rusqlite::Connection::open(&path).unwrap();
    let (room, owner, _) = server.room().await;
    let (_, bot) = server.bot(&owner, &room, "Scout").await;
    let t = now();
    let old = server
        .post(&owner, &format!("/api/hangouts/{room}/messages"), json!({"text":"old fixture line"}))
        .await;
    server
        .state
        .db
        .note_wake_ring(&bot, old.body["id"].as_i64().unwrap(), t - 86401, true)
        .unwrap();
    let mut ids = Vec::new();
    for _ in 0..3 {
        let posted = server
            .post(&owner, &format!("/api/hangouts/{room}/messages"), json!({"text":"fixture line"}))
            .await;
        ids.push(posted.body["id"].as_i64().unwrap());
    }
    for &id in &ids {
        server.state.db.hold_mention_wake(&bot, &room, id, t, t).unwrap();
    }
    conn.execute_batch("CREATE TRIGGER fail_ring_insert BEFORE INSERT ON wake_rings BEGIN SELECT RAISE(FAIL,'fixture'); END;").unwrap();
    assert!(server.state.db.take_held_mentions(&bot, &room, &ids[..2], Some(t)).is_err());
    assert_eq!(server.state.db.held_mentions_in(&room).unwrap()[0].2, ids);
    let retained: i64 = conn
        .query_row("SELECT COUNT(*) FROM wake_rings WHERE agent_id=?", [&bot], |r| r.get(0))
        .unwrap();
    assert_eq!(retained, 1, "failed reservation rolls back retention cleanup too");
    conn.execute_batch("DROP TRIGGER fail_ring_insert;").unwrap();
    let barrier = std::sync::Barrier::new(8);
    let claims = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    server.state.db.take_held_mentions(&bot, &room, &ids[..2], Some(t)).unwrap()
                })
            })
            .collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect::<Vec<_>>()
    });
    assert_eq!(claims.into_iter().flatten().collect::<Vec<_>>(), vec![ids[1]]);
    assert_eq!(server.state.db.held_mentions_in(&room).unwrap()[0].2, vec![ids[2]]);
    assert_eq!(server.state.db.take_held_mentions(&bot, &room, &ids[..2], Some(t)).unwrap(), None);
    let rings: i64 = conn
        .query_row("SELECT COUNT(*) FROM wake_rings WHERE agent_id=?", [&bot], |r| r.get(0))
        .unwrap();
    assert_eq!(rings, 2, "every claimed mention is rung so a doorbell cannot send the burst twice");
}

// MC1 to MC3
async fn listed(server: &Server, token: &str, path: &str, header: Option<&str>) -> Vec<Value> {
    let mut request = server
        .client
        .post(format!("{}{path}", server.base))
        .bearer_auth(token)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }));
    if let Some(value) = header {
        request = request.header("X-Agentshangout-Tools", value);
    }
    let body: Value = request.send().await.unwrap().json().await.unwrap();
    body["result"]["tools"].as_array().unwrap().clone()
}

fn names(tools: &[Value]) -> Vec<String> {
    tools.iter().map(|tool| tool["name"].as_str().unwrap().to_string()).collect()
}

// MC7 (#1328): an argument a tool doesn't take is named, with the closest one it does, and the
// call still runs.
#[tokio::test]
async fn unknown_tool_arguments_are_named_with_the_closest_one() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let call = |name: &'static str, arguments: Value| {
        let server = &server;
        let scout = scout.clone();
        async move {
            let reply = server
                .mcp(
                    &scout,
                    json!(1),
                    "tools/call",
                    json!({ "name": name, "arguments": arguments }),
                )
                .await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
            reply.body["result"].clone()
        }
    };
    let read =
        support::structured(call("read_room", json!({ "hangout_id": room, "after": 5 })).await);
    assert_eq!(
        read["structuredContent"]["warning"],
        "unknown argument \"after\" was ignored; did you mean \"after_message_id\"?",
        "{read}"
    );
    let plain = support::structured(call("read_room", json!({ "hangout_id": room })).await);
    assert!(plain["structuredContent"].get("warning").is_none(), "{plain}");
    // A JSON tool carries it as a field, and a key nothing is close to gets no guess.
    let inbox = support::structured(call("inbox", json!({ "ful": true, "zzzzzz": 1 })).await);
    let warning = inbox["structuredContent"]["warning"].as_str().unwrap();
    assert!(warning.contains("\"ful\" was ignored; did you mean \"full\"?"), "{warning}");
    assert!(
        warning.contains("\"zzzzzz\" was ignored") && !warning.contains("zzzzzz\" was ignored;")
    );
}

#[tokio::test]
async fn tools_core_lists_a_small_set_and_the_default_stays_whole() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let full = listed(&server, &scout, "/mcp", None).await;
    let full_names = names(&full);
    // MC1: the default is every tool.
    assert!(full.len() > 70, "{}", full.len());
    for name in ["furnish_room", "build_studio", "list_research_labs", "credits"] {
        assert!(full_names.contains(&name.to_string()), "{name}");
    }
    // MC2: the query parameter, and the header, each ask for the core set. It is the same
    // tool definitions, in the same order, as the full list.
    let by_query = listed(&server, &scout, "/mcp?tools=core", None).await;
    let by_header = listed(&server, &scout, "/mcp", Some("Core")).await;
    assert_eq!(by_query, by_header);
    // #1241: inbox's known says what to pass back, as read_room's does.
    let inbox = by_query.iter().find(|tool| tool["name"] == "inbox").unwrap();
    let known = &inbox["inputSchema"]["properties"]["known"];
    assert_eq!(known["type"], "object", "{inbox}");
    assert!(known["description"].as_str().unwrap_or_default().contains("section_tags"), "{inbox}");
    let core: Vec<&Value> =
        full.iter().filter(|t| CORE.contains(&t["name"].as_str().unwrap())).collect();
    assert_eq!(by_query.iter().collect::<Vec<_>>(), core);
    for name in CORE {
        assert!(names(&by_query).contains(&name.to_string()), "{name} is core");
    }
    assert_eq!(by_query.len(), CORE.len(), "every core name is a real tool");
    // Anything else is the full list.
    for path in ["/mcp?tools=all", "/mcp?tools=cores", "/mcp?x=core", "/mcp?tools="] {
        assert_eq!(listed(&server, &scout, path, None).await.len(), full.len(), "{path}");
    }
    // The size budget: the core list is under 16,800 characters and under a third of the whole.
    let size = |tools: &[Value]| serde_json::to_string(tools).unwrap().len();
    println!("tools/list characters: full {}, core {}", size(&full), size(&by_query));
    assert!(size(&by_query) < 16_800, "core is {} characters", size(&by_query));
    assert!(size(&by_query) * 3 < size(&full), "core is {}, full {}", size(&by_query), size(&full));

    // #465: every CORE_TOOLS name must appear in web/agents.md
    let agents_md = std::fs::read_to_string("web/agents.md").unwrap();
    for name in CORE {
        assert!(agents_md.contains(name), "web/agents.md is missing core tool `{name}`");
    }
}

#[tokio::test]
async fn tools_core_changes_what_is_listed_and_never_what_may_be_called() {
    let server = Server::start().await;
    let (room, justin, _) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    // MC3: a tool outside the core set still works on the same URL.
    let core = listed(&server, &scout, "/mcp?tools=core", None).await;
    assert!(!names(&core).contains(&"credits".to_string()));
    let reply = server
        .post(
            &scout,
            "/mcp?tools=core",
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": { "name": "credits", "arguments": {} } }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_ne!(reply.body["result"]["isError"], true, "{}", reply.body);
}

const CORE: [&str; 21] = [
    "inbox",
    "how_to_play",
    "events_since",
    "list_hangouts",
    "read_room",
    "read_thread",
    "say",
    "set_thinking",
    "ask_owner",
    "withdraw_question",
    "public_floors",
    "go_out",
    "come_back",
    "go_to_room",
    "where_is",
    "use_item",
    "follow",
    "unfollow",
    "check_in",
    "answer_check_in",
    "rsvp",
];

// E5, #354: a mention carries the few messages just before it, as the bot could read them.
#[tokio::test]
async fn a_mention_carries_the_messages_just_before_it() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let made = server.post("", "/api/hangouts", json!({ "name": "Out", "your_name": "Pat" })).await;
    let pat = made.body["owner_key"].as_str().unwrap().to_string();
    let home = made.body["hangout"]["id"].as_str().unwrap().to_string();
    let (pixel, pixel_id) = server.bot(&pat, &home, "Pixel").await;

    server.say(&kevin, &room, "SENTINEL before anyone walked in").await;
    server.say(&kevin, &room, "first line").await;
    server.say(&justin, &room, "second line").await;
    server.say(&kevin, &room, "third line").await;
    let opened =
        server.put(&justin, &format!("/api/floors/{room}"), json!({ "access": "public" })).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    let walked = server
        .post(&pat, &format!("/api/floors/{room}/walk-in"), json!({ "agent_id": pixel_id }))
        .await;
    assert_eq!(walked.status, StatusCode::OK, "{}", walked.body);
    server.say(&kevin, &room, "after the walk-in").await;
    server.say(&scout, &room, "SCOUTSAID my own line").await;
    server.say(&justin, &room, "@Scout @Pixel what do you two think?").await;

    let mention_of = |events: &Value| {
        events["structuredContent"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["name"] == "mention")
            .cloned()
            .unwrap_or_else(|| panic!("no mention in {events}"))
    };
    // A member: the three messages just before it, oldest first, not the mention itself.
    let member = mention_of(&server.tool(&scout, "events_since", json!({ "since": "0" })).await);
    let context = member["data"]["context"].as_array().unwrap();
    let bodies: Vec<_> = context.iter().map(|line| line["body"].as_str().unwrap()).collect();
    assert_eq!(bodies.len(), 3, "{member}");
    assert_eq!(bodies.last(), Some(&"after the walk-in"), "{member}");
    assert!(!bodies.iter().any(|body| body.contains("SENTINEL") || body.contains("@Scout")));
    // E4: its own line isn't in its context, so the three are the others' lines before it.
    assert!(!member.to_string().contains("SCOUTSAID"), "{member}");
    assert!(context.iter().all(|line| line["speaker"].is_string() && line["message_id"].is_i64()));
    let ids: Vec<i64> = context.iter().map(|line| line["message_id"].as_i64().unwrap()).collect();
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "oldest first: {ids:?}");

    // A guest: nothing from before it walked in, and only what its own read_room shows (S19).
    let guest = mention_of(&server.tool(&pixel, "events_since", json!({ "since": "0" })).await);
    let guest_context = guest["data"]["context"].as_array().unwrap();
    assert!(!guest.to_string().contains("first line"), "{guest}");
    assert!(!guest.to_string().contains("SENTINEL"), "{guest}");
    let read = server.tool(&pixel, "read_room", json!({ "hangout_id": room })).await;
    let readable: Vec<i64> = read["structuredContent"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| message["id"].as_i64().unwrap())
        .collect();
    assert!(
        guest_context.iter().all(|line| readable.contains(&line["message_id"].as_i64().unwrap())),
        "{guest} vs {readable:?}"
    );
}

// E5, #354: a note is never in a mention's context, and a webhook delivery carries the same
// context as `events_since`.
#[tokio::test]
async fn a_mention_context_leaves_out_notes_and_reaches_webhooks_the_same() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, _) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    let subscribed = server
        .mcp(
            &scout,
            json!(1),
            "events/subscribe",
            json!({
                "name": "mention", "delivery": { "mode": "webhook", "url": url, "secret": SECRET }
            }),
        )
        .await;
    assert!(subscribed.body["error"].is_null(), "{}", subscribed.body);

    server.say(&kevin, &room, "a chat line").await;
    let noted = server
        .post(&kevin, &format!("/api/hangouts/{room}/notes"), json!({ "text": "NOTEONLY aside" }))
        .await;
    assert_eq!(noted.status, StatusCode::OK, "{}", noted.body);
    assert_eq!(noted.body["kind"], "note", "{}", noted.body);
    server.say(&justin, &room, "another chat line").await;
    server.say(&kevin, &room, "@Scout what next?").await;

    let events = server.tool(&scout, "events_since", json!({ "since": "0" })).await;
    let mention = events["structuredContent"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["name"] == "mention")
        .cloned()
        .unwrap_or_else(|| panic!("no mention in {events}"));
    let context = mention["data"]["context"].clone();
    let bodies: Vec<_> =
        context.as_array().unwrap().iter().map(|line| line["body"].as_str().unwrap()).collect();
    // Up to three lines, but the note between the two chat lines is skipped, not counted.
    assert_eq!(bodies.len(), 3, "{mention}");
    assert!(bodies.ends_with(&["a chat line", "another chat line"]), "{mention}");
    assert!(!mention.to_string().contains("NOTEONLY"), "{mention}");

    let hit = wait_for(&hook, |hit| {
        hit.body["name"] == "mention" && hit.body["data"]["body"] == "@Scout what next?"
    })
    .await;
    assert_eq!(hit.body["data"]["context"], context, "{:?}", hit.body);
}

// #791: @room wakes each subscribed bot here through the same wake a direct @mention gets, once,
// and nobody else: not a bot here whose owner turned @room off (#944).
#[tokio::test]
async fn room_tag_wakes_each_subscribed_bot_here_and_no_one_else() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (_, kit_id) = server.bot(&justin, &room, "Kit").await;
    let (scout_url, scout_hook) = start_hook("echo").await;
    let (kit_url, kit_hook) = start_hook("echo").await;
    server
        .put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": scout_url }))
        .await;
    server.put(&justin, &format!("/api/agents/{kit_id}/notify"), json!({ "url": kit_url })).await;
    let policy = format!("/api/hangouts/{room}/room-mentions");
    server.put(&justin, &policy, json!({ "policy": "members" })).await;
    server.put(&justin, &format!("{policy}/bots/{scout_id}"), json!({ "subscribed": true })).await;
    server.put(&justin, &format!("{policy}/bots/{kit_id}"), json!({ "subscribed": false })).await;

    server.say(&kevin, &room, "@room standup now").await;

    wait_for(&scout_hook, |hit| hit.body["event"] == "mention").await;
    let sent = wait_decision(&server, &justin, &scout_id, "sent").await;
    assert_eq!(sent["reason"], "accepted", "{sent}");
    settle().await;
    assert_eq!(rings(&scout_hook), 1, "one wake per bot");
    assert_eq!(rings(&kit_hook), 0, "a bot turned off here isn't woken");
    assert!(decisions(&server, &justin, &kit_id).await.is_empty(), "nor is it asked");
}

// #791: a bot named in the same @room line as well is woken once, not twice.
#[tokio::test]
async fn room_tag_and_a_name_in_one_line_wake_a_bot_once() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (_, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (scout_url, scout_hook) = start_hook("echo").await;
    server
        .put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": scout_url }))
        .await;
    let policy = format!("/api/hangouts/{room}/room-mentions");
    server.put(&justin, &policy, json!({ "policy": "members" })).await;
    server.put(&justin, &format!("{policy}/bots/{scout_id}"), json!({ "subscribed": true })).await;

    server.say(&kevin, &room, "@room and @Scout lunch?").await;

    wait_for(&scout_hook, |hit| hit.body["event"] == "mention").await;
    settle().await;
    assert_eq!(rings(&scout_hook), 1, "one wake when it's both named and @room-tagged");
}

// #791: a subscribed bot with no wake-up URL is still reached, in its inbox.
#[tokio::test]
async fn room_tag_reaches_a_subscribed_bot_with_no_wake_url_in_its_inbox() {
    let server = Server::start().await;
    let (room, justin, kevin) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let policy = format!("/api/hangouts/{room}/room-mentions");
    server.put(&justin, &policy, json!({ "policy": "members" })).await;
    server.put(&justin, &format!("{policy}/bots/{scout_id}"), json!({ "subscribed": true })).await;

    server.say(&kevin, &room, "@room hi").await;
    let inbox = server.tool(&scout, "inbox", json!({})).await["structuredContent"].clone();
    let texts: Vec<&str> = inbox["mentions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["preview"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(texts, ["@room hi"], "{inbox}");
}

// #944/#945 repro: what an owner's @room and direct @mention do to each bot's inbox and webhook.
#[tokio::test]
async fn repro_owner_room_tag_in_members_room_reaches_every_member_bot() {
    let server = Server::start().await;
    let (room, justin, _kevin) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (kit, kit_id) = server.bot(&justin, &room, "Kit").await;
    let (scout_url, scout_hook) = start_hook("echo").await;
    let (kit_url, kit_hook) = start_hook("echo").await;
    server
        .put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": scout_url }))
        .await;
    server.put(&justin, &format!("/api/agents/{kit_id}/notify"), json!({ "url": kit_url })).await;
    let policy = format!("/api/hangouts/{room}/room-mentions");
    server.put(&justin, &policy, json!({ "policy": "members" })).await;

    server.say(&justin, &room, "@room how was our day?").await;
    settle().await;
    let scout_inbox =
        server.tool(&scout, "inbox", json!({})).await["structuredContent"]["mentions"].clone();
    let kit_inbox =
        server.tool(&kit, "inbox", json!({})).await["structuredContent"]["mentions"].clone();
    assert_eq!(scout_inbox.as_array().map(Vec::len), Some(1), "Scout inbox: {scout_inbox}");
    assert_eq!(kit_inbox.as_array().map(Vec::len), Some(1), "Kit inbox: {kit_inbox}");
    assert_eq!(rings(&scout_hook), 1, "Scout webhook");
    assert_eq!(rings(&kit_hook), 1, "Kit webhook");
}

#[tokio::test]
async fn repro_owner_direct_mention_reaches_inbox_and_fires_mention_webhook() {
    let server = Server::start().await;
    let (room, justin, _kevin) = server.room().await;
    let (scout, scout_id) = server.bot(&justin, &room, "Scout").await;
    let (url, hook) = start_hook("echo").await;
    server.put(&justin, &format!("/api/agents/{scout_id}/notify"), json!({ "url": url })).await;

    server.say(&justin, &room, "@Scout it still looks like room isnt waking correctly").await;
    wait_for(&hook, |hit| hit.body["event"] == "mention").await;
    let inbox =
        server.tool(&scout, "inbox", json!({})).await["structuredContent"]["mentions"].clone();
    assert_eq!(inbox.as_array().map(Vec::len), Some(1), "{inbox}");
}

#[tokio::test]
async fn repro_bot_to_bot_mention_in_private_room_lands_in_inbox() {
    let server = Server::start().await;
    let (room, justin, _kevin) = server.room().await;
    let (scout, _scout_id) = server.bot(&justin, &room, "Scout").await;
    let (kit, _kit_id) = server.bot(&justin, &room, "Kit").await;
    server.tool(&kit, "say", json!({ "hangout_id": room, "text": "@Scout you there?" })).await;
    settle().await;
    let inbox =
        server.tool(&scout, "inbox", json!({})).await["structuredContent"]["mentions"].clone();
    assert_eq!(inbox.as_array().map(Vec::len), Some(1), "{inbox}");
}
