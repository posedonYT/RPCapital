//! Append-only JSON Lines storage.
//!
//! Saving an operation appends one short line instead of rewriting the whole
//! history. A torn last line (power loss mid-write) or a hand-edited broken line
//! is skipped on load. The file is compacted atomically once dead records
//! (deletions, superseded goals) outweigh live ones.

use crate::ledger::Goal;
use crate::model::Entry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const COMPACT_MIN_RECORDS: usize = 256;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Record {
    #[serde(rename = "e")]
    Entry(Entry),
    #[serde(rename = "goal")]
    Goal(Goal),
    #[serde(rename = "del")]
    Delete(u64),
}

#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    pub entries: Vec<Entry>,
    /// Goal with the balance replayed exactly as the ledger changed it in memory:
    /// a goal record sets it, later entries and deletions shift it.
    pub goal: Goal,
    pub has_goal_record: bool,
    /// Lines that could not be parsed.
    pub skipped: usize,
}

pub struct Journal {
    path: PathBuf,
    records: usize,
    live_entries: usize,
    has_goal: bool,
    needs_newline: bool,
}

impl Journal {
    pub fn open(path: impl Into<PathBuf>) -> io::Result<(Journal, Loaded)> {
        let path = path.into();
        let text = match fs::read(&path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let (loaded, records) = parse(&text);
        let needs_newline = !text.is_empty() && !text.ends_with('\n');
        let journal = Journal { path, records, live_entries: loaded.entries.len(), has_goal: loaded.has_goal_record, needs_newline };
        Ok((journal, loaded))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn append(&mut self, record: &Record) -> io::Result<()> {
        let mut line = String::with_capacity(160);
        if self.needs_newline {
            line.push('\n');
        }
        line.push_str(&serde_json::to_string(record)?);
        line.push('\n');
        let mut file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        // One write call per record keeps lines whole even if another process appends.
        file.write_all(line.as_bytes())?;
        file.sync_data()?;
        self.needs_newline = false;
        self.records += 1;
        match record {
            Record::Entry(_) => self.live_entries += 1,
            Record::Delete(_) => self.live_entries = self.live_entries.saturating_sub(1),
            Record::Goal(_) => self.has_goal = true,
        }
        Ok(())
    }

    pub fn needs_compaction(&self) -> bool {
        let live = self.live_entries + usize::from(self.has_goal);
        self.records >= COMPACT_MIN_RECORDS && self.records > live * 2
    }

    /// Rewrites the journal with only live records. Atomic: a crash leaves the old file.
    pub fn compact(&mut self, entries: &[Entry], goal: &Goal) -> io::Result<()> {
        let tmp = self.path.with_extension("jsonl.tmp");
        {
            let mut out = io::BufWriter::new(File::create(&tmp)?);
            for entry in entries {
                serde_json::to_writer(&mut out, &Record::Entry(entry.clone()))?;
                out.write_all(b"\n")?;
            }
            serde_json::to_writer(&mut out, &Record::Goal(goal.clone()))?;
            out.write_all(b"\n")?;
            out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        }
        fs::rename(&tmp, &self.path)?;
        self.records = entries.len() + 1;
        self.live_entries = entries.len();
        self.has_goal = true;
        self.needs_newline = false;
        Ok(())
    }
}

/// Returns the folded state and the number of non-empty lines.
pub fn parse(text: &str) -> (Loaded, usize) {
    let mut entries: HashMap<u64, Entry> = HashMap::new();
    let mut loaded = Loaded::default();
    let mut records = 0;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        records += 1;
        match serde_json::from_str::<Record>(line) {
            Ok(Record::Entry(e)) => {
                loaded.goal.balance += e.body.cash_delta();
                if let Some(old) = entries.insert(e.id, e) {
                    loaded.goal.balance -= old.body.cash_delta();
                }
            }
            Ok(Record::Delete(id)) => {
                if let Some(old) = entries.remove(&id) {
                    loaded.goal.balance -= old.body.cash_delta();
                }
            }
            Ok(Record::Goal(g)) => {
                loaded.goal = g;
                loaded.has_goal_record = true;
            }
            Err(_) => loaded.skipped += 1,
        }
    }
    loaded.entries = entries.into_values().collect();
    loaded.entries.sort_by_key(|e| (e.ts, e.id));
    (loaded, records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Body;
    use crate::test_util::TempDir;

    fn entry(id: u64) -> Entry {
        Entry { id, ts: 1000 + id as i64, body: Body::Work { job: "Порт".into(), level: 2, income: 100 * id as i64 } }
    }

    fn goal(balance: i64) -> Goal {
        Goal { name: "Дом".into(), target: 10, balance }
    }

    #[test]
    fn missing_file_loads_empty_and_first_append_creates_it() {
        let dir = TempDir::new();
        let (mut j, loaded) = Journal::open(dir.path().join("j.jsonl")).unwrap();
        assert_eq!(loaded, Loaded::default());
        j.append(&Record::Entry(entry(1))).unwrap();
        let (_, loaded) = Journal::open(j.path()).unwrap();
        assert_eq!(loaded.entries, [entry(1)]);
    }

    #[test]
    fn appends_one_line_per_record_and_replays_deletes_and_latest_goal() {
        let dir = TempDir::new();
        let path = dir.path().join("j.jsonl");
        let (mut j, _) = Journal::open(&path).unwrap();
        for r in [Record::Entry(entry(1)), Record::Goal(goal(1)), Record::Entry(entry(2)), Record::Delete(1), Record::Goal(goal(2))] {
            j.append(&r).unwrap();
        }
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 5);
        let (_, loaded) = Journal::open(&path).unwrap();
        assert_eq!(loaded, Loaded { entries: vec![entry(2)], goal: goal(2), has_goal_record: true, skipped: 0 });
    }

    #[test]
    fn replayed_goal_balance_matches_the_in_memory_ledger() {
        use crate::ledger::Ledger;
        let dir = TempDir::new();
        let path = dir.path().join("j.jsonl");
        let (mut j, _) = Journal::open(&path).unwrap();
        let mut ledger = Ledger::default();
        let add = |ledger: &mut Ledger, j: &mut Journal, body: Body| {
            let e = ledger.add(body, 5).clone();
            j.append(&Record::Entry(e.clone())).unwrap();
            e.id
        };
        let first = add(&mut ledger, &mut j, Body::Purchase { name: "A".into(), cost: 300, shot: None });
        ledger.goal = goal(1000);
        j.append(&Record::Goal(ledger.goal.clone())).unwrap();
        add(&mut ledger, &mut j, Body::Sale { name: "A".into(), cost: 300, income: 450, shot: None });
        ledger.remove(first);
        j.append(&Record::Delete(first)).unwrap();
        assert_eq!(ledger.goal.balance, 1000 + 450 + 300);
        let (_, loaded) = Journal::open(&path).unwrap();
        assert_eq!(loaded.goal, ledger.goal);
        assert_eq!(loaded.entries, ledger.entries());
        j.compact(ledger.entries(), &ledger.goal).unwrap();
        assert_eq!(Journal::open(&path).unwrap().1.goal, ledger.goal);
    }

    #[test]
    fn torn_and_garbage_lines_are_skipped_and_next_append_starts_a_new_line() {
        let dir = TempDir::new();
        let path = dir.path().join("j.jsonl");
        let good = serde_json::to_string(&Record::Entry(entry(1))).unwrap();
        fs::write(&path, format!("{good}\nnot json\n\n{{\"e\":{{\"id\":2,\"ts\"")).unwrap();
        let (mut j, loaded) = Journal::open(&path).unwrap();
        assert_eq!((loaded.entries.len(), loaded.skipped), (1, 2));
        j.append(&Record::Entry(entry(3))).unwrap();
        let (_, loaded) = Journal::open(&path).unwrap();
        assert_eq!(loaded.entries, [entry(1), entry(3)]);
        assert_eq!(loaded.skipped, 2);
    }

    #[test]
    fn compaction_triggers_on_dead_records_and_preserves_state() {
        let dir = TempDir::new();
        let path = dir.path().join("j.jsonl");
        let (mut j, _) = Journal::open(&path).unwrap();
        for id in 1..=200 {
            j.append(&Record::Entry(entry(id))).unwrap();
        }
        assert!(!j.needs_compaction());
        for id in 1..=190 {
            j.append(&Record::Delete(id)).unwrap();
        }
        assert!(j.needs_compaction());
        let (_, before) = Journal::open(&path).unwrap();
        j.compact(&before.entries, &goal(7)).unwrap();
        assert!(!j.needs_compaction());
        assert!(!path.with_extension("jsonl.tmp").exists());
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 11);
        let (_, after) = Journal::open(&path).unwrap();
        assert_eq!(after.entries, before.entries);
        assert_eq!(after.goal, goal(7));
    }

    #[test]
    fn many_goal_edits_alone_also_trigger_compaction() {
        let dir = TempDir::new();
        let (mut j, _) = Journal::open(dir.path().join("j.jsonl")).unwrap();
        for b in 0..300 {
            j.append(&Record::Goal(goal(b))).unwrap();
        }
        assert!(j.needs_compaction());
    }

    #[test]
    fn record_format_is_stable() {
        assert_eq!(serde_json::to_string(&Record::Delete(5)).unwrap(), r#"{"del":5}"#);
        let line = serde_json::to_string(&Record::Entry(entry(1))).unwrap();
        assert_eq!(line, r#"{"e":{"id":1,"ts":1001,"t":"work","job":"Порт","level":2,"income":100}}"#);
    }
}
