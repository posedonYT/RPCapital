//! In-memory ledger. Entries stay sorted by time, so every period query is a
//! binary search plus a scan over that period only — never the whole history.

use crate::model::{Body, Entry};
use serde::{Deserialize, Serialize};

pub const HOUR_MS: i64 = 3_600_000;
pub const DAY_MS: i64 = 24 * HOUR_MS;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Goal {
    pub name: String,
    pub target: i64,
    pub balance: i64,
}

impl Default for Goal {
    fn default() -> Self {
        Goal { name: "На новый автомобиль".into(), target: 5_000_000, balance: 0 }
    }
}

impl Goal {
    pub fn percent(&self) -> i64 {
        if self.target <= 0 { 0 } else { (self.balance.max(0) * 100 / self.target).min(100) }
    }

    pub fn remaining(&self) -> i64 {
        (self.target - self.balance).max(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Period {
    Session,
    #[default]
    Today,
    Week,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Trade,
    Work,
}

impl Filter {
    pub fn matches(self, body: &Body) -> bool {
        match self {
            Filter::All => true,
            Filter::Trade => !body.is_work(),
            Filter::Work => body.is_work(),
        }
    }
}

/// Start of a period in unix ms. `offset_s` is the local UTC offset; weeks start on Monday.
pub fn period_start(period: Period, now: i64, session_start: i64, offset_s: i64) -> i64 {
    let local_day = (now + offset_s * 1000).div_euclid(DAY_MS);
    let day_start = |day: i64| day * DAY_MS - offset_s * 1000;
    match period {
        Period::Session => session_start,
        Period::Today => day_start(local_day),
        // 1970-01-01 was a Thursday: +3 makes Monday weekday 0.
        Period::Week => day_start(local_day - (local_day + 3).rem_euclid(7)),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub trade: i64,
    pub work: i64,
    pub sales: usize,
    pub payouts: usize,
    pub ops: usize,
    pub first_ts: Option<i64>,
    pub last_ts: Option<i64>,
}

impl Summary {
    pub fn total(&self) -> i64 {
        self.trade + self.work
    }
}

/// Earnings per hour. For the session it is session time; for calendar periods it is
/// the span between the first and the last operation, at least one hour, so a single
/// early payout does not produce an absurd rate.
pub fn per_hour(period: Period, s: &Summary, now: i64, session_start: i64) -> i64 {
    let span = match period {
        Period::Session => (now - session_start).max(60_000),
        _ => match (s.first_ts, s.last_ts) {
            (Some(a), Some(b)) => (b - a).max(HOUR_MS),
            _ => return 0,
        },
    };
    (s.total() as i128 * HOUR_MS as i128 / span as i128) as i64
}

/// Cumulative profit per bucket: `buckets + 1` points, the first is always 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chart {
    pub trade: Vec<i64>,
    pub work: Vec<i64>,
}

#[derive(Default)]
pub struct Ledger {
    entries: Vec<Entry>,
    pub goal: Goal,
    next_id: u64,
}

impl Ledger {
    pub fn new(mut entries: Vec<Entry>, goal: Goal) -> Self {
        entries.sort_by_key(|e| (e.ts, e.id));
        let next_id = entries.iter().map(|e| e.id).max().map_or(1, |m| m + 1);
        Ledger { entries, goal, next_id }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn add(&mut self, body: Body, ts: i64) -> &Entry {
        let entry = Entry { id: self.next_id, ts, body };
        self.next_id += 1;
        self.goal.balance += entry.body.cash_delta();
        // Clock adjustments are rare; the common case is a push at the end.
        let at = self.entries.partition_point(|e| e.ts <= ts);
        self.entries.insert(at, entry);
        &self.entries[at]
    }

    pub fn remove(&mut self, id: u64) -> Option<Entry> {
        let at = self.entries.iter().rposition(|e| e.id == id)?;
        let entry = self.entries.remove(at);
        self.goal.balance -= entry.body.cash_delta();
        Some(entry)
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().rev().find(|e| e.id == id)
    }

    /// Entries with `since <= ts < until`.
    pub fn range(&self, since: i64, until: i64) -> &[Entry] {
        let a = self.entries.partition_point(|e| e.ts < since);
        let b = self.entries.partition_point(|e| e.ts < until).max(a);
        &self.entries[a..b]
    }

    pub fn summary(&self, since: i64, until: i64) -> Summary {
        let range = self.range(since, until);
        let mut s = Summary { ops: range.len(), first_ts: range.first().map(|e| e.ts), last_ts: range.last().map(|e| e.ts), ..Summary::default() };
        for e in range {
            match &e.body {
                Body::Work { income, .. } => {
                    s.work += income;
                    s.payouts += 1;
                }
                Body::Sale { .. } => {
                    s.trade += e.body.profit();
                    s.sales += 1;
                }
                Body::Purchase { .. } | Body::Exchange { .. } => {}
            }
        }
        s
    }

    pub fn recent(&self, filter: Filter, limit: usize) -> impl Iterator<Item = &Entry> {
        self.entries.iter().rev().filter(move |e| filter.matches(&e.body)).take(limit)
    }

    pub fn count(&self, filter: Filter) -> usize {
        match filter {
            Filter::All => self.entries.len(),
            _ => self.entries.iter().filter(|e| filter.matches(&e.body)).count(),
        }
    }

    pub fn chart(&self, since: i64, until: i64, buckets: usize) -> Chart {
        let mut trade = vec![0i64; buckets + 1];
        let mut work = vec![0i64; buckets + 1];
        let span = (until - since).max(1) as i128;
        for e in self.range(since, until) {
            let i = 1 + ((e.ts - since) as i128 * buckets as i128 / span).min(buckets as i128 - 1) as usize;
            if e.body.is_work() { work[i] += e.body.profit() } else { trade[i] += e.body.profit() }
        }
        for i in 1..=buckets {
            trade[i] += trade[i - 1];
            work[i] += work[i - 1];
        }
        Chart { trade, work }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-11-24 12:00 UTC, a Tuesday.
    const NOON: i64 = 1_795_521_600_000;

    fn work(income: i64) -> Body {
        Body::Work { job: "Ферма".into(), level: 1, income }
    }

    fn sale(cost: i64, income: i64) -> Body {
        Body::Sale { name: "Sultan".into(), cost, income, shot: None }
    }

    fn buy(cost: i64) -> Body {
        Body::Purchase { name: "Sultan".into(), cost, shot: None }
    }

    #[test]
    fn periods_follow_local_midnight_and_monday() {
        assert_eq!(period_start(Period::Session, NOON, 42, 0), 42);
        assert_eq!(period_start(Period::Today, NOON, 0, 0), NOON - 12 * HOUR_MS);
        // Moscow (+3): local midnight is 21:00 UTC of the previous day.
        assert_eq!(period_start(Period::Today, NOON, 0, 3 * 3600), NOON - 15 * HOUR_MS);
        // Monday 2026-11-23 00:00 UTC.
        assert_eq!(period_start(Period::Week, NOON, 0, 0), NOON - DAY_MS - 12 * HOUR_MS);
        // At 01:00 local on Monday in +3 it is still Sunday in UTC: the week must start that Monday.
        let monday_1am_msk = NOON - DAY_MS - 12 * HOUR_MS - 2 * HOUR_MS;
        assert_eq!(period_start(Period::Week, monday_1am_msk, 0, 3 * 3600), NOON - DAY_MS - 15 * HOUR_MS);
    }

    #[test]
    fn negative_offsets_and_pre_epoch_days_do_not_break_rounding() {
        let start = period_start(Period::Today, NOON, 0, -5 * 3600);
        assert_eq!(start, NOON - 7 * HOUR_MS);
        assert!(period_start(Period::Week, -1, 0, 0) <= -1);
    }

    #[test]
    fn add_updates_goal_balance_and_remove_reverts_it() {
        let mut l = Ledger::new(vec![], Goal { balance: 1000, ..Goal::default() });
        let id = l.add(buy(400), NOON).id;
        l.add(sale(400, 700), NOON + 1);
        assert_eq!(l.goal.balance, 1300);
        assert_eq!(l.remove(id).map(|e| e.body), Some(buy(400)));
        assert_eq!(l.goal.balance, 1700);
        assert!(l.remove(id).is_none());
    }

    #[test]
    fn ids_continue_after_loaded_entries_and_order_survives_clock_jumps() {
        let mut l = Ledger::new(vec![Entry { id: 9, ts: NOON, body: work(1) }, Entry { id: 3, ts: NOON - 5, body: work(1) }], Goal::default());
        assert_eq!(l.entries()[0].id, 3);
        assert_eq!(l.add(work(1), NOON - 1).id, 10);
        let ts: Vec<_> = l.entries().iter().map(|e| e.ts).collect();
        assert!(ts.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn summary_counts_only_realized_profit_inside_bounds() {
        let mut l = Ledger::default();
        l.add(work(100), NOON - 1);
        l.add(buy(500), NOON);
        l.add(sale(500, 800), NOON + 10);
        l.add(work(50), NOON + 20);
        l.add(work(7), NOON + 30); // `until` is exclusive
        let s = l.summary(NOON, NOON + 30);
        assert_eq!((s.trade, s.work, s.sales, s.payouts, s.ops), (300, 50, 1, 1, 3));
        assert_eq!((s.first_ts, s.last_ts), (Some(NOON), Some(NOON + 20)));
        assert_eq!(l.summary(NOON + 100, NOON + 50), Summary::default());
    }

    #[test]
    fn summary_matches_brute_force_on_random_history() {
        let mut seed = 0x2545F4914F6CDD1Du64;
        let mut rnd = |m: i64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % m as u64) as i64
        };
        let mut l = Ledger::default();
        for _ in 0..2000 {
            let body = match rnd(3) {
                0 => work(rnd(10_000) + 1),
                1 => buy(rnd(10_000) + 1),
                _ => sale(rnd(10_000), rnd(10_000) + 1),
            };
            l.add(body, NOON + rnd(7 * DAY_MS));
        }
        for _ in 0..50 {
            let (a, b) = (NOON + rnd(7 * DAY_MS), NOON + rnd(7 * DAY_MS));
            let s = l.summary(a, b);
            let brute: i64 = l.entries().iter().filter(|e| e.ts >= a && e.ts < b).map(|e| e.body.profit()).sum();
            assert_eq!(s.total(), brute);
            let chart = l.chart(a, b, 12);
            assert_eq!(chart.trade[12] + chart.work[12], brute);
        }
    }

    #[test]
    fn per_hour_uses_session_time_or_active_span() {
        let s = Summary { work: 100_000, first_ts: Some(0), last_ts: Some(4 * HOUR_MS), ..Summary::default() };
        assert_eq!(per_hour(Period::Session, &s, 2 * HOUR_MS, 0), 50_000);
        assert_eq!(per_hour(Period::Today, &s, 0, 0), 25_000);
        let single = Summary { work: 900, first_ts: Some(5), last_ts: Some(5), ..Summary::default() };
        assert_eq!(per_hour(Period::Week, &single, 0, 0), 900);
        assert_eq!(per_hour(Period::Today, &Summary::default(), 0, 0), 0);
        assert_eq!(per_hour(Period::Session, &s, 0, 0), 100_000 * 60, "session clamps to one minute");
    }

    #[test]
    fn chart_is_cumulative_per_series() {
        let mut l = Ledger::default();
        l.add(work(10), NOON);
        l.add(sale(0, 5), NOON + 50);
        l.add(work(1), NOON + 99);
        let c = l.chart(NOON, NOON + 100, 4);
        assert_eq!(c.work, [0, 10, 10, 10, 11]);
        assert_eq!(c.trade, [0, 0, 0, 5, 5]);
    }

    #[test]
    fn recent_and_count_respect_filters() {
        let mut l = Ledger::default();
        for i in 0..8 {
            l.add(if i % 2 == 0 { work(i) } else { buy(i + 1) }, NOON + i);
        }
        let ids: Vec<_> = l.recent(Filter::Work, 3).map(|e| e.ts - NOON).collect();
        assert_eq!(ids, [6, 4, 2]);
        assert_eq!((l.count(Filter::All), l.count(Filter::Trade), l.count(Filter::Work)), (8, 4, 4));
    }

    #[test]
    fn goal_progress_is_clamped() {
        let g = |balance| Goal { name: String::new(), target: 1000, balance };
        assert_eq!((g(-5).percent(), g(620).percent(), g(5000).percent()), (0, 62, 100));
        assert_eq!((g(620).remaining(), g(5000).remaining()), (380, 0));
        assert_eq!(Goal { target: 0, ..g(10) }.percent(), 0);
    }
}
