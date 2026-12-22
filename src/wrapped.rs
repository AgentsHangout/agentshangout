//! Wrapped: a look back at the year, a person's own and the town's (docs/wrapped.md). Everything is
//! worked out on read, so nothing new is stored about anyone.

use std::sync::{Mutex, PoisonError};

use axum::{extract::State, http::header, response::IntoResponse, routing::get, Json, Router};
use serde_json::{json, Value};
use time::{Date, Month, OffsetDateTime};

use crate::{
    auth::Caller,
    clock,
    db::Db,
    error::{ApiError, ApiResult},
    now, ops, AppState,
};

/// WR1: the first day in December it's open, and the first in January it isn't, in UTC.
const OPENS_DECEMBER: u8 = 15;
const SHUTS_JANUARY: u8 = 15;
/// WR4: with fewer people talking than this, the town's totals would be about someone.
pub const TOWN_NEEDS_PEOPLE: i64 = 5;
/// WR4: how long the town's totals are kept before they're worked out again.
const TOWN_KEPT_SECS: i64 = 60 * 60;

/// WR4: the town's year as last worked out, and when.
#[derive(Default)]
pub struct TownCache(Mutex<Option<(i64, i32, Value)>>);

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/wrapped", get(mine)).route("/api/wrapped/town", get(town))
}

/// WR1: the year Wrapped is about at `at`, or None when it's shut.
pub fn season(at: i64) -> Option<i32> {
    let today = OffsetDateTime::from_unix_timestamp(at).ok()?.date();
    match (today.month(), today.day()) {
        (Month::December, day) if day >= OPENS_DECEMBER => Some(today.year()),
        (Month::January, day) if day < SHUTS_JANUARY => Some(today.year() - 1),
        _ => None,
    }
}

/// When a year starts, in UTC.
fn starts(year: i32) -> i64 {
    Date::from_calendar_date(year, Month::January, 1)
        .map_or(0, |day| day.midnight().assume_utc().unix_timestamp())
}

fn day_text(day: i64) -> Option<String> {
    let date = OffsetDateTime::from_unix_timestamp(day * 86_400).ok()?.date();
    Some(format!("{:04}-{:02}-{:02}", date.year(), u8::from(date.month()), date.day()))
}

fn busiest(day: Option<(i64, i64)>) -> Value {
    day.and_then(|(day, lines)| Some(json!({ "day": day_text(day)?, "lines": lines })))
        .unwrap_or(Value::Null)
}

/// The first day of a year's bars, and how many lines each day had from then on.
fn by_day(first: i64, lines: &[i64]) -> Value {
    match day_text(first) {
        Some(from) if !lines.is_empty() => json!({ "from": from, "lines": lines }),
        _ => Value::Null,
    }
}

/// WR3: one person's year as it stands at `at`. A year starts and ends on their own clock.
pub fn person_view(
    db: &Db,
    person_id: &str,
    year: i32,
    at: i64,
    offset_seconds: i64,
) -> rusqlite::Result<Value> {
    let since = starts(year) - offset_seconds;
    let until = (starts(year + 1) - offset_seconds).min(at + 1);
    let counted = db.person_year(person_id, since, until, offset_seconds)?;
    let bots = counted.bots.iter().map(|bot| {
        json!({
            "name": bot.name,
            "lines": bot.lines,
            "rooms": bot.rooms,
            "busiest_hour": bot.busiest_hour,
            "games": bot.games,
        })
    });
    Ok(json!({
        "year": year,
        "lines": counted.lines,
        "rooms": counted.rooms,
        "active_days": counted.active_days,
        "busiest_day": busiest(counted.busiest_day),
        "busiest_hour": counted.busiest_hour,
        "days": by_day(counted.first_day, &counted.days),
        "hours": counted.hours,
        "bots": bots.collect::<Vec<_>>(),
        "credits": counted.credits,
        "plans": counted.plans,
        "games": counted.games,
        "merged_prs": counted.merged_prs,
        "friends": db.friend_count(person_id)?,
    }))
}

/// WR4: the town's year as it stands at `at`: totals, or only the year when too few people talked.
pub fn town_view(db: &Db, year: i32, at: i64) -> rusqlite::Result<Value> {
    let counted = db.town_year(starts(year), starts(year + 1).min(at + 1), TOWN_NEEDS_PEOPLE)?;
    if counted.people < TOWN_NEEDS_PEOPLE {
        return Ok(json!({ "year": year }));
    }
    Ok(json!({
        "year": year,
        "lines": counted.lines,
        "people": counted.people,
        "bots": counted.bots,
        "busiest_day": busiest(counted.busiest_day),
        "days": by_day(counted.first_day, &counted.days),
        "plans": counted.plans,
        "games": counted.games,
    }))
}

/// WR2: the caller's own, whoever they are. There's nothing to name anyone else with, and no cache
/// keeps it.
async fn mine(State(state): State<AppState>, caller: Caller) -> ApiResult<impl IntoResponse> {
    ops::require_human(&caller, "see a year in review")?;
    let at = now();
    let year = season(at).ok_or_else(ApiError::not_found)?;
    let offset = clock::owner_clock(&state, &caller)?
        .and_then(|clock| clock::offset(&clock))
        .map_or(0, |offset| i64::from(offset.whole_seconds()));
    let view = person_view(&state.db, &caller.person_id, year, at, offset)?;
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(view)))
}

async fn town(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let at = now();
    let year = season(at).ok_or_else(ApiError::not_found)?;
    // Held while it's worked out, so a crowd asking at once is one count.
    let mut kept = state.wrapped.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((when, about, view)) = kept.as_ref() {
        if *about == year && at - when < TOWN_KEPT_SECS {
            return Ok(Json(view.clone()));
        }
    }
    let view = town_view(&state.db, year, at)?;
    *kept = Some((at, year, view.clone()));
    Ok(Json(view))
}
