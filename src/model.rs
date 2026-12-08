//! Operation rules. Monetary values are whole GTA dollars.
//!
//! Each operation kind is its own enum variant, so an entry can never carry
//! fields that do not belong to it (e.g. a purchase with a "received" screenshot).

use serde::{Deserialize, Serialize};

pub const MAX_DOLLARS: i64 = 1_000_000_000;
pub const MAX_LEVEL: u32 = 1000;
pub const MAX_NAME_CHARS: usize = 60;

/// Job list from the "Заработок" section of the GTA5RP Wiki (snapshot 24.11.2026).
pub const JOB_GROUPS: &[(&str, &[(&str, &str)])] = &[
    ("Начальные работы", &[
        ("Стройка", "start-work/construction"),
        ("Порт", "start-work/port"),
        ("Шахта", "start-work/mine"),
        ("Ферма", "start-work/farm"),
    ]),
    ("Работы с лицензией", &[
        ("Такси", "lic-work/taxi"),
        ("Водитель автобуса", "lic-work/bus"),
        ("Электрик", "lic-work/electrician"),
        ("Механик", "lic-work/mechanic"),
        ("Дальнобойщик", "lic-work/trucker"),
        ("Инкассатор", "lic-work/collector"),
    ]),
    ("Специальные заработки", &[
        ("Поиск сокровищ", "special-work/treasures"),
        ("Почта", "special-work/postman"),
        ("Курьер", "special-work/courier"),
        ("Рыбалка", "special-work/fishing"),
        ("Охота", "special-work/hunting"),
        ("Дайвинг", "special-work/diving"),
        ("Пожарный", "special-work/firefighter"),
    ]),
];

pub fn jobs() -> impl Iterator<Item = (&'static str, &'static str)> {
    JOB_GROUPS.iter().flat_map(|(_, jobs)| jobs.iter().copied())
}

pub fn wiki_url(path: &str) -> String {
    format!("https://wiki.gta5rp.com/docs/{path}")
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u64,
    /// Unix time, milliseconds.
    pub ts: i64,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t")]
pub enum Body {
    #[serde(rename = "work")]
    Work { job: String, level: u32, income: i64 },
    #[serde(rename = "buy")]
    Purchase { name: String, cost: i64, #[serde(default, skip_serializing_if = "Option::is_none")] shot: Option<String> },
    #[serde(rename = "sell")]
    Sale { name: String, cost: i64, income: i64, #[serde(default, skip_serializing_if = "Option::is_none")] shot: Option<String> },
    #[serde(rename = "swap")]
    Exchange {
        name: String,
        received: String,
        /// Supplement: negative when the player paid extra, positive when received.
        cash: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shot: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shot_received: Option<String>,
    },
}

impl Body {
    /// Realized profit. Purchases and exchanges move cash but realize nothing.
    pub fn profit(&self) -> i64 {
        match self {
            Body::Work { income, .. } => *income,
            Body::Sale { cost, income, .. } => income - cost,
            Body::Purchase { .. } | Body::Exchange { .. } => 0,
        }
    }

    /// Change of the cash balance.
    pub fn cash_delta(&self) -> i64 {
        match self {
            Body::Work { income, .. } => *income,
            Body::Purchase { cost, .. } => -cost,
            Body::Sale { income, .. } => *income,
            Body::Exchange { cash, .. } => *cash,
        }
    }

    pub fn is_work(&self) -> bool {
        matches!(self, Body::Work { .. })
    }

    pub fn name(&self) -> &str {
        match self {
            Body::Work { job, .. } => job,
            Body::Purchase { name, .. } | Body::Sale { name, .. } | Body::Exchange { name, .. } => name,
        }
    }

    pub fn shots(&self) -> impl Iterator<Item = &str> {
        let (a, b) = match self {
            Body::Work { .. } => (None, None),
            Body::Purchase { shot, .. } | Body::Sale { shot, .. } => (shot.as_deref(), None),
            Body::Exchange { shot, shot_received, .. } => (shot.as_deref(), shot_received.as_deref()),
        };
        a.into_iter().chain(b)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Operation {
    #[default]
    Purchase,
    Exchange,
    Sale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    None,
    Paid,
    Received,
}

/// Raw form input, exactly as typed by the player.
#[derive(Clone, Debug, Default)]
pub enum Draft {
    Trade {
        operation: Operation,
        name: String,
        received_name: String,
        cost: String,
        income: String,
        direction: Direction,
        amount: String,
        shot: Option<String>,
        shot_received: Option<String>,
    },
    Work { job: String, level: String, income: String },
    #[default]
    Empty,
}

pub fn dollars(value: &str, min: i64) -> Result<i64, &'static str> {
    const MSG: &str = "Введи корректную сумму в целых долларах.";
    // Accept "420 000" as typed with thousands separators, nothing else.
    let digits: String = value.trim().chars().filter(|c| !matches!(c, ' ' | '\u{a0}' | '\u{202f}')).collect();
    let n: i64 = digits.parse().map_err(|_| MSG)?;
    if n < min || n > MAX_DOLLARS { Err(MSG) } else { Ok(n) }
}

pub fn text(value: &str) -> Result<String, &'static str> {
    let name = value.trim();
    let len = name.chars().count();
    if len == 0 || len > MAX_NAME_CHARS { Err("Укажи название: от 1 до 60 символов.") } else { Ok(name.to_owned()) }
}

pub fn level(value: &str) -> Result<u32, &'static str> {
    match value.trim().parse::<u32>() {
        Ok(n) if n <= MAX_LEVEL => Ok(n),
        _ => Err("Укажи уровень работы целым числом от 0 до 1000."),
    }
}

impl Draft {
    pub fn validate(&self) -> Result<Body, &'static str> {
        match self {
            Draft::Empty => Err("Выбери тип операции."),
            Draft::Work { job, level: lvl, income } => {
                if !jobs().any(|(name, _)| name == job) {
                    return Err("Выбери работу из списка.");
                }
                Ok(Body::Work { job: job.clone(), level: level(lvl)?, income: dollars(income, 1)? })
            }
            Draft::Trade { operation, name, received_name, cost, income, direction, amount, shot, shot_received } => {
                let name = text(name)?;
                Ok(match operation {
                    Operation::Purchase => Body::Purchase { name, cost: dollars(cost, 1)?, shot: shot.clone() },
                    Operation::Sale => Body::Sale { name, cost: dollars(cost, 0)?, income: dollars(income, 1)?, shot: shot.clone() },
                    Operation::Exchange => {
                        let received = text(received_name)?;
                        let cash = match direction {
                            Direction::None => 0,
                            Direction::Paid => -dollars(amount, 1)?,
                            Direction::Received => dollars(amount, 1)?,
                        };
                        Body::Exchange { name, received, cash, shot: shot.clone(), shot_received: shot_received.clone() }
                    }
                })
            }
        }
    }

    /// Live preview under the form: (label, signed amount). Never fails.
    pub fn preview(&self) -> (&'static str, i64) {
        let num = |s: &str| dollars(s, i64::MIN).unwrap_or(0);
        match self {
            Draft::Empty => ("", 0),
            Draft::Work { income, .. } => ("Доход от работы", num(income)),
            Draft::Trade { operation: Operation::Purchase, cost, .. } => ("Расход на покупку", -num(cost)),
            Draft::Trade { operation: Operation::Sale, cost, income, .. } => ("Чистая прибыль", num(income) - num(cost)),
            Draft::Trade { operation: Operation::Exchange, direction, amount, .. } => (
                "Изменение баланса",
                match direction {
                    Direction::None => 0,
                    Direction::Paid => -num(amount),
                    Direction::Received => num(amount),
                },
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trade(operation: Operation) -> Draft {
        Draft::Trade {
            operation,
            name: "Karin Sultan".into(),
            received_name: String::new(),
            cost: String::new(),
            income: String::new(),
            direction: Direction::None,
            amount: String::new(),
            shot: None,
            shot_received: None,
        }
    }

    fn with(mut d: Draft, f: impl FnOnce(&mut Draft)) -> Draft {
        f(&mut d);
        d
    }

    fn set_trade(d: &mut Draft, cost_v: &str, income_v: &str) {
        if let Draft::Trade { cost, income, .. } = d {
            *cost = cost_v.into();
            *income = income_v.into();
        }
    }

    #[test]
    fn purchase_reduces_cash_without_realizing_a_loss() {
        let b = with(trade(Operation::Purchase), |d| set_trade(d, "420000", "")).validate().unwrap();
        assert_eq!(b.profit(), 0);
        assert_eq!(b.cash_delta(), -420_000);
    }

    #[test]
    fn sale_realizes_profit_separately_from_cash_proceeds() {
        let b = with(trade(Operation::Sale), |d| set_trade(d, "420000", "478000")).validate().unwrap();
        assert_eq!(b.profit(), 58_000);
        assert_eq!(b.cash_delta(), 478_000);
    }

    #[test]
    fn sale_below_cost_records_a_loss_and_zero_cost_is_allowed() {
        let b = with(trade(Operation::Sale), |d| set_trade(d, "420000", "400000")).validate().unwrap();
        assert_eq!(b.profit(), -20_000);
        let gift = with(trade(Operation::Sale), |d| set_trade(d, "0", "5000")).validate().unwrap();
        assert_eq!(gift.profit(), 5000);
    }

    #[test]
    fn exchange_handles_every_supplement_direction_and_keeps_both_shots() {
        for (dir, delta) in [(Direction::None, 0), (Direction::Paid, -10_000), (Direction::Received, 10_000)] {
            let b = with(trade(Operation::Exchange), |d| {
                if let Draft::Trade { received_name, direction, amount, shot, shot_received, .. } = d {
                    *received_name = "Obey Tailgater".into();
                    *direction = dir;
                    *amount = "10000".into();
                    *shot = Some("a.jpg".into());
                    *shot_received = Some("b.jpg".into());
                }
            })
            .validate()
            .unwrap();
            assert_eq!(b.cash_delta(), delta);
            assert_eq!(b.profit(), 0);
            assert_eq!(b.shots().collect::<Vec<_>>(), ["a.jpg", "b.jpg"]);
        }
    }

    #[test]
    fn non_exchange_operations_drop_the_second_screenshot() {
        let b = with(trade(Operation::Purchase), |d| {
            set_trade(d, "123", "");
            if let Draft::Trade { shot, shot_received, .. } = d {
                *shot = Some("a.jpg".into());
                *shot_received = Some("b.jpg".into());
            }
        })
        .validate()
        .unwrap();
        assert_eq!(b.shots().collect::<Vec<_>>(), ["a.jpg"]);
    }

    #[test]
    fn work_stores_job_level_zero_and_pay() {
        let b = Draft::Work { job: "Ферма".into(), level: "0".into(), income: "18500".into() }.validate().unwrap();
        assert_eq!(b, Body::Work { job: "Ферма".into(), level: 0, income: 18_500 });
        assert_eq!(b.profit(), 18_500);
        assert_eq!(b.cash_delta(), 18_500);
        assert_eq!(b.shots().count(), 0);
    }

    #[test]
    fn all_17_jobs_are_unique_and_selectable() {
        let names: Vec<_> = jobs().map(|(n, _)| n).collect();
        assert_eq!(names.len(), 17);
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 17);
        for job in names {
            assert!(Draft::Work { job: job.into(), level: "3".into(), income: "1200".into() }.validate().is_ok());
        }
    }

    #[test]
    fn invalid_amounts_names_and_levels_are_rejected() {
        for cost in ["", "-1", "2.5", "NaN", "Infinity", "1000000001", "1e3", "12abc"] {
            assert!(with(trade(Operation::Purchase), |d| set_trade(d, cost, "")).validate().is_err(), "{cost:?}");
        }
        let blank = with(trade(Operation::Exchange), |d| {
            if let Draft::Trade { received_name, .. } = d {
                *received_name = " ".into();
            }
        });
        assert!(blank.validate().is_err());
        let zero_supplement = with(trade(Operation::Exchange), |d| {
            if let Draft::Trade { received_name, direction, amount, .. } = d {
                *received_name = "Test".into();
                *direction = Direction::Paid;
                *amount = "0".into();
            }
        });
        assert!(zero_supplement.validate().is_err());
        for lvl in ["", "-1", "1.5", "1001"] {
            assert!(Draft::Work { job: "Ферма".into(), level: lvl.into(), income: "100".into() }.validate().is_err(), "{lvl:?}");
        }
        assert!(Draft::Work { job: "Fake".into(), level: "1".into(), income: "100".into() }.validate().is_err());
        assert!(Draft::Empty.validate().is_err());
    }

    #[test]
    fn names_are_limited_by_characters_not_bytes() {
        assert_eq!(text(&"ж".repeat(60)).unwrap().chars().count(), 60);
        assert!(text(&"ж".repeat(61)).is_err());
        assert_eq!(text("  Sultan ").unwrap(), "Sultan");
    }

    #[test]
    fn amounts_accept_thousands_separators() {
        assert_eq!(dollars("420 000", 1), Ok(420_000));
        assert_eq!(dollars("1\u{a0}000", 1), Ok(1000));
        assert_eq!(dollars(" 1000000000 ", 1), Ok(MAX_DOLLARS));
    }

    #[test]
    fn preview_matches_validated_amounts_and_tolerates_garbage() {
        let sale = with(trade(Operation::Sale), |d| set_trade(d, "100", "150"));
        assert_eq!(sale.preview(), ("Чистая прибыль", 50));
        assert_eq!(sale.preview().1, sale.validate().unwrap().profit());
        let junk = with(trade(Operation::Purchase), |d| set_trade(d, "abc", ""));
        assert_eq!(junk.preview(), ("Расход на покупку", 0));
    }

    #[test]
    fn serialized_entries_are_compact_and_round_trip() {
        let e = Entry { id: 7, ts: 1_700_000_000_000, body: Body::Purchase { name: "Sultan".into(), cost: 5, shot: None } };
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(json, r#"{"id":7,"ts":1700000000000,"t":"buy","name":"Sultan","cost":5}"#);
        assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), e);
    }
}
