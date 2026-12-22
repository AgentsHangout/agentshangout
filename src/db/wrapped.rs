//! What Wrapped counts (docs/wrapped.md), read from what's already kept.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::*;

/// WR3: one of a person's bots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotYear {
    pub name: String,
    pub lines: i64,
    pub rooms: i64,
    pub busiest_hour: Option<i64>,
    pub games: i64,
}

/// WR3: one person's year.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonYear {
    /// Chat lines by them and their bots.
    pub lines: i64,
    pub rooms: i64,
    pub active_days: i64,
    /// The day, in days since 1970 on their clock, and how many lines it had.
    pub busiest_day: Option<(i64, i64)>,
    pub busiest_hour: Option<i64>,
    /// Lines by day, from the first day to the last, and by hour of the day.
    pub days: Vec<i64>,
    pub first_day: i64,
    pub hours: Vec<i64>,
    /// Their chattiest, most first.
    pub bots: Vec<BotYear>,
    /// Hangout Credits paid to them, from everything that pays.
    pub credits: i64,
    pub plans: i64,
    pub games: i64,
    pub merged_prs: i64,
}

/// WR4: the town's year, as totals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TownYear {
    pub lines: i64,
    /// People who talked, or whose bots did.
    pub people: i64,
    pub bots: i64,
    pub busiest_day: Option<(i64, i64)>,
    /// Lines by day, from the first day to the last. A day too few people talked on is 0.
    pub days: Vec<i64>,
    pub first_day: i64,
    pub plans: i64,
    pub games: i64,
}

/// How many bots a year names.
const BOTS_NAMED: usize = 5;

/// What's counted about a bot on the way to its `BotYear`.
#[derive(Default)]
struct BotCount {
    name: String,
    lines: i64,
    rooms: BTreeSet<String>,
    hours: BTreeMap<i64, i64>,
}

/// Every day from the first to the last, with the quiet ones as 0.
fn day_by_day(counts: &BTreeMap<i64, i64>) -> (i64, Vec<i64>) {
    match (counts.keys().next(), counts.keys().next_back()) {
        (Some(first), Some(last)) => {
            (*first, (*first..=*last).map(|day| counts.get(&day).copied().unwrap_or(0)).collect())
        }
        _ => (0, Vec::new()),
    }
}

/// The most, and the earliest of any that tie.
fn most(counts: &BTreeMap<i64, i64>) -> Option<(i64, i64)> {
    counts.iter().map(|(key, count)| (*key, *count)).max_by_key(|(key, count)| (*count, -*key))
}

impl Db {
    /// WR3: from `since` up to `until`, with days and hours on a clock `offset_seconds` from UTC.
    pub fn person_year(
        &self,
        person_id: &str,
        since: i64,
        until: i64,
        offset_seconds: i64,
    ) -> rusqlite::Result<PersonYear> {
        let conn = self.conn();
        let mut year = PersonYear::default();
        let mut rooms = BTreeSet::new();
        let mut days = BTreeMap::new();
        let mut hours = BTreeMap::new();
        // By id, since two bots can have one name.
        let mut bots: HashMap<String, BotCount> = HashMap::new();
        let mut lines = conn.prepare(
            "SELECT m.hangout_id, m.created_at, a.id, a.name
             FROM messages m LEFT JOIN agents a ON a.id = m.agent_id
             WHERE m.created_at >= ?2 AND m.created_at < ?3 AND m.kind = 'chat'
               AND m.person_id = ?1
               AND NOT EXISTS (SELECT 1 FROM bot_homes home
                               WHERE home.agent_id = m.agent_id AND home.is_house = 1)",
        )?;
        let mut rows = lines.query(params![person_id, since, until])?;
        while let Some(row) = rows.next()? {
            let at = row.get::<_, i64>(1)? + offset_seconds;
            year.lines += 1;
            let hour = at.rem_euclid(86_400) / 3_600;
            rooms.insert(row.get::<_, String>(0)?);
            *days.entry(at.div_euclid(86_400)).or_insert(0) += 1;
            *hours.entry(hour).or_insert(0) += 1;
            if let Some(bot) = row.get::<_, Option<String>>(2)? {
                let count = bots.entry(bot).or_default();
                count.name = row.get(3)?;
                count.lines += 1;
                count.rooms.insert(row.get(0)?);
                *count.hours.entry(hour).or_insert(0) += 1;
            }
        }
        year.rooms = rooms.len() as i64;
        year.active_days = days.len() as i64;
        year.busiest_day = most(&days);
        year.busiest_hour = most(&hours).map(|(hour, _)| hour);
        (year.first_day, year.days) = day_by_day(&days);
        year.hours = (0..24).map(|hour| hours.get(&hour).copied().unwrap_or(0)).collect();
        let mut bots = bots.into_iter().collect::<Vec<_>>();
        bots.sort_by(|(_, a), (_, b)| b.lines.cmp(&a.lines).then_with(|| a.name.cmp(&b.name)));
        for (id, count) in bots.into_iter().take(BOTS_NAMED) {
            let games = conn.query_row(
                "SELECT COUNT(*) FROM game_plays
                 WHERE person_id = ?1 AND agent_id = ?2 AND at >= ?3 AND at < ?4",
                params![person_id, id, since, until],
                |row| row.get(0),
            )?;
            year.bots.push(BotYear {
                name: count.name,
                lines: count.lines,
                rooms: count.rooms.len() as i64,
                busiest_hour: most(&count.hours).map(|(hour, _)| hour),
                games,
            });
        }
        (year.plans, year.games, year.merged_prs, year.credits) = conn.query_row(
            "SELECT (SELECT COUNT(*) FROM rsvps r JOIN events e ON e.id = r.event_id
                     WHERE r.person_id = ?1 AND r.response = 'yes' AND e.status = 'confirmed'
                       AND e.ends_at >= ?2 AND e.ends_at < ?3),
                    (SELECT COUNT(*) FROM game_plays
                     WHERE person_id = ?1 AND at >= ?2 AND at < ?3),
                    (SELECT COUNT(*) FROM merged_pr_payouts
                     WHERE person_id = ?1 AND merged_at >= ?2 AND merged_at < ?3),
                    (SELECT COALESCE(SUM(amount), 0) FROM (
                       SELECT amount, created_at AS at FROM credit_paid WHERE person_id = ?1
                       UNION ALL SELECT amount, created_at FROM merged_pr_payouts WHERE person_id = ?1
                       UNION ALL SELECT amount, created_at FROM contribution_payouts
                                  WHERE recipient_id = ?1
                       UNION ALL SELECT amount, created_at FROM coin_drops WHERE person_id = ?1
                       UNION ALL SELECT amount, created_at FROM bot_tips WHERE recipient_id = ?1
                       UNION ALL SELECT amount, settled_at FROM question_bounties
                                  WHERE recipient_id = ?1 AND status = 'paid')
                     WHERE at >= ?2 AND at < ?3)",
            params![person_id, since, until],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        Ok(year)
    }

    /// WR4: totals from `since` up to `until`, with days in UTC. A day is shown only when
    /// `day_needs` people talked on it.
    pub fn town_year(&self, since: i64, until: i64, day_needs: i64) -> rusqlite::Result<TownYear> {
        let conn = self.conn();
        let (lines, people, bots, plans, games) = conn.query_row(
            "SELECT COUNT(*), COUNT(DISTINCT person_id), COUNT(DISTINCT agent_id),
                    (SELECT COUNT(*) FROM events WHERE status = 'confirmed'
                       AND ends_at >= ?1 AND ends_at < ?2),
                    (SELECT COUNT(*) FROM game_plays WHERE at >= ?1 AND at < ?2)
             FROM messages WHERE created_at >= ?1 AND created_at < ?2 AND kind = 'chat'",
            params![since, until],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )?;
        let mut by_day = conn.prepare(
            "SELECT created_at / 86400, COUNT(*) FROM messages
             WHERE created_at >= ?1 AND created_at < ?2 AND kind = 'chat'
             GROUP BY 1 HAVING COUNT(DISTINCT person_id) >= ?3",
        )?;
        let days = by_day
            .query_map(params![since, until, day_needs], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<BTreeMap<i64, i64>>>()?;
        let busiest_day = most(&days);
        let (first_day, days) = day_by_day(&days);
        Ok(TownYear { lines, people, bots, busiest_day, days, first_day, plans, games })
    }
}
