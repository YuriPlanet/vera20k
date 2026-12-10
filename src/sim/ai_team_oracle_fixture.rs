//! Readers of `tools/ai_team_oracle.json`, the native run's rows for the
//! computer's team creation and unit choice. The unit-choice tests here and
//! the team scripts' tests above this crate replay them.

use serde_json::Value;

/// One section's rows.
pub fn rows(section: &str) -> Vec<Value> {
    let oracle: Value =
        serde_json::from_str(crate::test_fixture::text("tools/ai_team_oracle.json")).unwrap();
    oracle[section].as_array().unwrap().clone()
}

/// A dword as the original held it; the stubs record arguments unsigned.
pub fn dword(value: &Value) -> i32 {
    value.as_i64().unwrap() as u32 as i32
}

pub fn dwords(value: &Value) -> Vec<i32> {
    value.as_array().unwrap().iter().map(dword).collect()
}

pub fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

pub fn index(value: &Value) -> usize {
    usize::try_from(value.as_u64().unwrap()).unwrap()
}

pub fn events<'a>(row: &'a Value, kind: &str) -> Vec<&'a Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == kind)
        .collect()
}

/// The original's draws, `(low, high, answer)`, all on the Scenario RNG
/// (`Scenario+0x218`).
pub fn native_draws(row: &Value) -> Vec<(i32, i32, i32)> {
    events(row, "draw")
        .into_iter()
        .map(|draw| {
            assert_eq!(draw[1], 0x218, "a draw off the Scenario RNG");
            (dword(&draw[2]), dword(&draw[3]), dword(&draw[4]))
        })
        .collect()
}

/// `RandomRanged` answering a row's `answers` in order.
pub struct Draws {
    answers: std::vec::IntoIter<i32>,
    asked: Vec<(i32, i32, i32)>,
}

impl Draws {
    pub fn new(row: &Value) -> Self {
        Self {
            answers: dwords(&row["answers"]).into_iter(),
            asked: Vec::new(),
        }
    }

    pub fn draw(&mut self, low: i32, high: i32) -> i32 {
        let value = self.answers.next().expect("an answer for every draw");
        self.asked.push((low, high, value));
        value
    }

    /// The draws asked so far, `(low, high, answer)`.
    pub fn asked(&self) -> &[(i32, i32, i32)] {
        &self.asked
    }
}
