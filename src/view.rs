//! Pure view-model builders: ledger data in, display strings out.

use crate::format::{money, short, signed};
use crate::ledger::{Chart, Filter, Ledger, Period, DAY_MS};
use crate::model::Body;
use crate::{format, HistoryRow};

pub const HISTORY_LIMIT: usize = 5;
pub const CHART_BUCKETS: usize = 12;
const VIEW_W: f64 = 600.0;
const VIEW_H: f64 = 170.0;
const TOP_PAD: f64 = 10.0;

pub const TONE_MUTED: i32 = 0;
pub const TONE_GREEN: i32 = 1;
pub const TONE_RED: i32 = 2;

pub fn history_rows(ledger: &Ledger, filter: Filter, today_start: i64, offset_s: i64) -> Vec<HistoryRow> {
    ledger
        .recent(filter, HISTORY_LIMIT)
        .map(|e| {
            let dash = || "—".to_string();
            let (sub, tag, invested, income, profit, tone) = match &e.body {
                Body::Work { level, income, .. } => (format!("Уровень работы: {level}"), "Работа", dash(), money(*income), signed(*income), TONE_GREEN),
                Body::Purchase { cost, .. } => (String::new(), "Покупка", money(*cost), dash(), dash(), TONE_MUTED),
                Body::Sale { cost, income, .. } => {
                    let p = income - cost;
                    (String::new(), "Продажа", money(*cost), money(*income), signed(p), if p < 0 { TONE_RED } else { TONE_GREEN })
                }
                Body::Exchange { received, cash, .. } => (
                    format!("Взамен: {received}"),
                    "Обмен",
                    if *cash < 0 { money(-cash) } else { dash() },
                    if *cash > 0 { money(*cash) } else { dash() },
                    dash(),
                    TONE_MUTED,
                ),
            };
            let time = if e.ts >= today_start { format::time_of_day(e.ts, offset_s) } else { format::date_time(e.ts, offset_s) };
            HistoryRow {
                id: e.id as i32,
                work: e.body.is_work(),
                name: e.body.name().into(),
                sub: sub.into(),
                tag: tag.into(),
                time: time.into(),
                invested: invested.into(),
                income: income.into(),
                profit: profit.into(),
                tone,
                shots: e.body.shots().next().is_some(),
            }
        })
        .collect()
}

/// Smallest 1/2/2.5/5 × 10ⁿ that is ≥ `v`, so axis labels stay round.
pub fn nice_ceiling(v: i64) -> i64 {
    if v <= 0 {
        return 0;
    }
    let mut magnitude = 1i64;
    while magnitude.saturating_mul(10) <= v && magnitude < i64::MAX / 10 {
        magnitude *= 10;
    }
    for step in [10, 20, 25, 50, 100] {
        let candidate = magnitude.saturating_mul(step) / 10;
        if candidate >= v {
            return candidate;
        }
    }
    magnitude.saturating_mul(10)
}

#[derive(Debug, PartialEq)]
pub struct ChartView {
    pub trade: String,
    pub work: String,
    pub area: String,
    pub y_labels: Vec<String>,
}

pub fn chart_view(chart: &Chart) -> ChartView {
    let all = chart.trade.iter().chain(&chart.work);
    let lo = -nice_ceiling(-all.clone().copied().min().unwrap_or(0).min(0));
    let hi = nice_ceiling(all.copied().max().unwrap_or(0)).max(if lo < 0 { 0 } else { 1000 });
    let range = (hi - lo).max(1) as f64;
    let path = |values: &[i64]| {
        let n = (values.len().max(2) - 1) as f64;
        let mut d = String::with_capacity(values.len() * 14);
        for (i, v) in values.iter().enumerate() {
            let x = i as f64 * VIEW_W / n;
            let y = VIEW_H - (*v - lo) as f64 / range * (VIEW_H - TOP_PAD);
            d.push_str(&format!("{}{} {}", if i == 0 { "M" } else { " L" }, round1(x), round1(y)));
        }
        d
    };
    let trade = path(&chart.trade);
    let area = format!("{trade} L{VIEW_W} {VIEW_H} L0 {VIEW_H} Z");
    let y_labels = (0..5).map(|i| short(hi - (hi - lo) * i / 4)).collect();
    ChartView { trade, work: path(&chart.work), area, y_labels }
}

fn round1(v: f64) -> String {
    let s = format!("{:.1}", v);
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}

/// Six evenly spaced axis labels: clock times for short periods, dates for a week.
pub fn x_labels(period: Period, since: i64, until: i64, offset_s: i64) -> Vec<String> {
    (0..6)
        .map(|i| {
            let ts = since + (until - since) * i / 5;
            if period == Period::Week && until - since > DAY_MS {
                format::date_time(ts, offset_s)[..5].to_string()
            } else {
                format::time_of_day(ts, offset_s)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{Goal, HOUR_MS};

    const NOON: i64 = 1_795_521_600_000;

    fn ledger() -> Ledger {
        let mut l = Ledger::new(vec![], Goal::default());
        l.add(Body::Work { job: "Ферма".into(), level: 0, income: 18_500 }, NOON - DAY_MS);
        l.add(Body::Purchase { name: "Karin Sultan".into(), cost: 420_000, shot: Some("a.jpg".into()) }, NOON);
        l.add(Body::Sale { name: "Karin Sultan".into(), cost: 420_000, income: 400_000, shot: None }, NOON + 1);
        l.add(Body::Exchange { name: "A".into(), received: "B".into(), cash: -10_000, shot: None, shot_received: Some("b.jpg".into()) }, NOON + 2);
        l
    }

    #[test]
    fn history_rows_describe_each_operation_newest_first() {
        let rows = history_rows(&ledger(), Filter::All, NOON - 12 * HOUR_MS, 0);
        let tags: Vec<_> = rows.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["Обмен", "Продажа", "Покупка", "Работа"]);
        let swap = &rows[0];
        assert_eq!((swap.sub.as_str(), swap.invested.as_str(), swap.income.as_str(), swap.profit.as_str()), ("Взамен: B", "$\u{a0}10\u{a0}000", "—", "—"));
        assert!(swap.shots);
        assert_eq!((rows[1].tone, rows[1].profit.as_str()), (TONE_RED, "−\u{a0}$\u{a0}20\u{a0}000"));
        assert_eq!((rows[2].profit.as_str(), rows[2].tone, rows[2].shots), ("—", TONE_MUTED, true));
        assert_eq!((rows[3].sub.as_str(), rows[3].time.as_str()), ("Уровень работы: 0", "23.11 12:00"));
        assert_eq!(rows[2].time, "12:00");
    }

    #[test]
    fn history_is_limited_and_filtered() {
        let mut l = ledger();
        for i in 0..10 {
            l.add(Body::Work { job: "Порт".into(), level: 1, income: 1 }, NOON + 10 + i);
        }
        assert_eq!(history_rows(&l, Filter::All, 0, 0).len(), HISTORY_LIMIT);
        assert!(history_rows(&l, Filter::Trade, 0, 0).iter().all(|r| !r.work));
        assert_eq!(history_rows(&l, Filter::Trade, 0, 0).len(), 3);
    }

    #[test]
    fn nice_ceiling_picks_round_values() {
        let cases = [(0, 0), (-5, 0), (1, 1), (7, 10), (11, 20), (21, 25), (26, 50), (284_500, 500_000), (250_000, 250_000), (1_000, 1_000)];
        for (v, want) in cases {
            assert_eq!(nice_ceiling(v), want, "{v}");
        }
        assert!(nice_ceiling(i64::MAX) > 0);
    }

    #[test]
    fn chart_paths_span_the_viewbox() {
        let c = Chart { trade: vec![0, 50_000, 100_000], work: vec![0, 0, 25_000] };
        let v = chart_view(&c);
        assert_eq!(v.trade, "M0 170 L300 90 L600 10");
        assert_eq!(v.work, "M0 170 L300 170 L600 130");
        assert!(v.area.starts_with(&v.trade) && v.area.ends_with("L600 170 L0 170 Z"));
        assert_eq!(v.y_labels, ["100k", "75k", "50k", "25k", "0"]);
    }

    #[test]
    fn empty_and_negative_charts_stay_drawable() {
        let flat = chart_view(&Chart { trade: vec![0; 13], work: vec![0; 13] });
        assert_eq!(flat.y_labels, ["1k", "750", "500", "250", "0"]);
        assert!(flat.trade.ends_with("L600 170"));
        let loss = chart_view(&Chart { trade: vec![0, -20_000], work: vec![0, 0] });
        assert_eq!(loss.y_labels.last().unwrap(), "−20k");
        assert_eq!(loss.trade, "M0 10 L600 170");
        let single = chart_view(&Chart { trade: vec![5], work: vec![5] });
        assert!(single.trade.starts_with('M'));
    }

    #[test]
    fn x_labels_use_times_or_dates() {
        let today = x_labels(Period::Today, NOON - 12 * HOUR_MS, NOON, 0);
        assert_eq!(today, ["00:00", "02:24", "04:48", "07:12", "09:36", "12:00"]);
        let week = x_labels(Period::Week, NOON - 5 * DAY_MS, NOON, 0);
        assert_eq!(week.first().unwrap(), "19.11");
        assert_eq!(week.last().unwrap(), "24.11");
    }
}
