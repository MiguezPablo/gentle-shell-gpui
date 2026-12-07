//! How often each `/` command was used, as the `gentle-slash-frecency` Pi
//! extension records it in `<agent dir>/slash-frecency.json`: a port of the
//! extension's `score` and its ordering, so the `/` menu shows the commands a
//! person actually reaches for first without moving anything else.

use std::collections::HashMap;

use serde_json::Value;

/// How many used commands the `/` menu moves to its top.
pub const TOP: usize = 3;

/// A week, the score's half-life, in milliseconds.
const HALF_LIFE_MS: f64 = 7. * 24. * 60. * 60. * 1000.;

/// One command's recorded usage: how many times it was used and when (epoch
/// milliseconds, like the extension writes it).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Usage {
    count: f64,
    last_used: f64,
}

impl Usage {
    /// `count × 0.5^(age / week)`: half the weight every week since its last
    /// use. A clock that went back never makes it look fresher than it is.
    fn score(&self, now_ms: f64) -> f64 {
        let age = (now_ms - self.last_used).max(0.);
        self.count * 0.5f64.powf(age / HALF_LIFE_MS)
    }
}

/// The commands with recorded usage. A file that is missing, unreadable or
/// not the extension's document leaves it empty: nothing to reorder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Store {
    commands: HashMap<String, Usage>,
}

impl Store {
    /// The store `raw` holds; empty when it isn't the extension's JSON.
    pub fn parse(raw: &str) -> Self {
        serde_json::from_str::<Value>(raw)
            .map(|value| Self::from_value(&value))
            .unwrap_or_default()
    }

    /// The store a parsed `slash-frecency.json` holds. Entries the extension
    /// could not have written (a count that isn't a positive integer, a
    /// `lastUsed` that isn't a number) are dropped.
    pub fn from_value(value: &Value) -> Self {
        let Some(commands) = value.get("commands").and_then(Value::as_object) else {
            return Self::default();
        };
        let mut store = Self::default();
        for (name, entry) in commands {
            let count = entry
                .get("count")
                .and_then(Value::as_f64)
                .filter(|count| count.is_finite() && *count > 0. && count.fract() == 0.);
            let last_used = entry
                .get("lastUsed")
                .and_then(Value::as_f64)
                .filter(|last_used| last_used.is_finite());
            let (Some(count), Some(last_used)) = (count, last_used) else {
                continue;
            };
            // A key may carry the slash the command is typed with.
            let name = name.strip_prefix('/').unwrap_or(name);
            store
                .commands
                .insert(name.to_string(), Usage { count, last_used });
        }
        store
    }

    /// `name`'s score at `now_ms`; `None` when there is no usage for it.
    pub fn score(&self, name: &str, now_ms: f64) -> Option<f64> {
        self.commands.get(name).map(|usage| usage.score(now_ms))
    }
}

/// `items` reordered for the `/` menu: the `top` commands with usage and the
/// highest score first, by score, then every other row in the order it had.
/// A stable permutation of `0..items.len()`: it never adds or drops a row, and
/// with no usage recorded the order is the one it came in.
pub fn order<T>(
    items: &[T],
    store: &Store,
    now_ms: f64,
    top: usize,
    key: impl Fn(&T) -> &str,
) -> Vec<usize> {
    let mut used: Vec<(usize, f64)> = items
        .iter()
        .enumerate()
        .filter_map(|(at, item)| store.score(key(item), now_ms).map(|score| (at, score)))
        .collect();
    // Descending, and `sort_by` is stable: equal scores keep the menu's order.
    used.sort_by(|a, b| b.1.total_cmp(&a.1));
    used.truncate(top);
    let mut first = vec![false; items.len()];
    for (at, _) in &used {
        first[*at] = true;
    }
    let mut order: Vec<usize> = used.into_iter().map(|(at, _)| at).collect();
    order.extend((0..items.len()).filter(|at| !first[*at]));
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_MS: f64 = 24. * 60. * 60. * 1000.;
    /// A fixed "now" for the ordering tests.
    const NOW: f64 = 1_767_225_600_000.;

    /// A `slash-frecency.json` with `entries` as the extension writes them:
    /// `(key, {"count": …, "lastUsed": …})` pairs, values written by hand so a
    /// test can also hold what the extension never writes.
    fn store_json(entries: &[(&str, &str)]) -> String {
        let entries: Vec<String> = entries
            .iter()
            .map(|(name, entry)| format!("\"{name}\": {entry}"))
            .collect();
        format!(r#"{{"commands": {{{}}}}}"#, entries.join(", "))
    }

    /// One valid entry, used `count` times, last at `last_used`.
    fn used(count: u32, last_used: f64) -> String {
        format!(r#"{{"count": {count}, "lastUsed": {last_used}}}"#)
    }

    /// The store a file with `(name, count, last_used)` entries holds.
    fn store(entries: &[(&str, u32, f64)]) -> Store {
        let entries: Vec<(&str, String)> = entries
            .iter()
            .map(|(name, count, last_used)| (*name, used(*count, *last_used)))
            .collect();
        let entries: Vec<(&str, &str)> = entries
            .iter()
            .map(|(name, entry)| (*name, entry.as_str()))
            .collect();
        Store::parse(&store_json(&entries))
    }

    /// `items` as the menu would show them after [`order`], checking it is a
    /// permutation of every row.
    fn ordered(items: &[&str], store: &Store, top: usize) -> Vec<String> {
        let at = order(items, store, NOW, top, |name| name);
        let mut sorted = at.clone();
        sorted.sort_unstable();
        assert_eq!(
            sorted,
            (0..items.len()).collect::<Vec<_>>(),
            "a permutation"
        );
        at.iter().map(|&at| items[at].to_string()).collect()
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn a_missing_or_empty_store_leaves_the_menu_alone() {
        for raw in ["", "{}", r#"{"commands": {}}"#, r#"{"commands": []}"#] {
            let store = Store::parse(raw);
            assert_eq!(
                ordered(&["a", "b", "c"], &store, TOP),
                names(&["a", "b", "c"]),
                "{raw}"
            );
        }
    }

    #[test]
    fn json_that_is_not_the_extension_document_is_an_empty_store() {
        for raw in [
            "not json",
            "null",
            "[]",
            r#"{"commands": 3}"#,
            r#"{"commands": {"a": 1}}"#,
            r#"{"a": {"count": 1, "lastUsed": 0}}"#,
        ] {
            let store = Store::parse(raw);
            assert_eq!(store.score("a", NOW), None, "{raw}");
            assert_eq!(
                ordered(&["a", "b"], &store, TOP),
                names(&["a", "b"]),
                "{raw}"
            );
        }
    }

    #[test]
    fn entries_the_extension_could_not_have_written_are_dropped() {
        let raw = store_json(&[
            ("zero", &used(0, 0.)),
            ("negative", r#"{"count": -2, "lastUsed": 10}"#),
            ("fractional", r#"{"count": 1.5, "lastUsed": 10}"#),
            ("text-count", r#"{"count": "3", "lastUsed": 10}"#),
            ("no-count", r#"{"lastUsed": 10}"#),
            ("no-last-used", r#"{"count": 3}"#),
            ("text-last-used", r#"{"count": 3, "lastUsed": "yesterday"}"#),
            ("good", &used(3, 10.)),
        ]);
        let store = Store::parse(&raw);
        for dropped in [
            "zero",
            "negative",
            "fractional",
            "text-count",
            "no-count",
            "no-last-used",
            "text-last-used",
        ] {
            assert_eq!(store.score(dropped, 10.), None, "{dropped}");
        }
        // The valid one is read, and only it reaches the menu.
        assert_eq!(store.score("good", 10.), Some(3.));
        assert_eq!(
            ordered(&["zero", "good", "negative"], &store, TOP),
            names(&["good", "zero", "negative"])
        );
    }

    #[test]
    fn a_key_may_carry_the_slash_the_command_is_typed_with() {
        let store = Store::parse(&store_json(&[("/skill:java", &used(12, 0.))]));
        assert_eq!(store.score("skill:java", 0.), Some(12.));
    }

    #[test]
    fn the_score_is_halved_every_week() {
        let store = store(&[("x", 12, 0.)]);
        assert_eq!(store.score("x", 0.), Some(12.));
        assert_eq!(store.score("x", 7. * DAY_MS), Some(6.));
        assert_eq!(store.score("x", 14. * DAY_MS), Some(3.));
        // Half a week in, the decay is the square root of a half.
        let half_week = store.score("x", 3.5 * DAY_MS).expect("a score");
        assert!(
            (half_week - 12. * 0.5f64.sqrt()).abs() < 1e-9,
            "{half_week}"
        );
    }

    #[test]
    fn a_clock_that_went_back_does_not_inflate_the_score() {
        let store = store(&[("x", 12, NOW)]);
        assert_eq!(store.score("x", NOW), Some(12.));
        assert_eq!(store.score("x", NOW - 30. * DAY_MS), Some(12.));
    }

    #[test]
    fn the_most_used_commands_go_first() {
        let store = store(&[("b", 10, NOW), ("d", 5, NOW), ("e", 1, NOW)]);
        assert_eq!(
            ordered(&["a", "b", "c", "d", "e"], &store, TOP),
            names(&["b", "d", "e", "a", "c"])
        );
    }

    #[test]
    fn a_used_command_outside_the_top_three_keeps_its_place() {
        // `a` was used once, but `b`, `c` and `d` score higher: `a` stays
        // where it was among the rows that didn't move (before `e`).
        let store = store(&[
            ("a", 1, NOW),
            ("b", 100, NOW),
            ("c", 50, NOW),
            ("d", 25, NOW),
            ("e", 1, NOW),
        ]);
        assert_eq!(
            ordered(&["a", "b", "c", "d", "e"], &store, TOP),
            names(&["b", "c", "d", "a", "e"])
        );
    }

    #[test]
    fn equal_scores_keep_the_menu_order() {
        let store = store(&[("a", 1, NOW), ("b", 1, NOW), ("c", 1, NOW), ("d", 1, NOW)]);
        assert_eq!(
            ordered(&["x", "a", "b", "c", "d"], &store, TOP),
            names(&["a", "b", "c", "x", "d"])
        );
    }

    #[test]
    fn the_top_count_is_a_parameter() {
        let store = store(&[("a", 4, NOW), ("b", 3, NOW), ("c", 2, NOW), ("d", 1, NOW)]);
        let menu = ["d", "c", "b", "a"];
        assert_eq!(ordered(&menu, &store, 1), names(&["a", "d", "c", "b"]));
        assert_eq!(ordered(&menu, &store, 2), names(&["a", "b", "d", "c"]));
        assert_eq!(ordered(&menu, &store, 4), names(&["a", "b", "c", "d"]));
        // Nothing used: no parameter moves anything.
        let empty = Store::default();
        assert_eq!(ordered(&menu, &empty, 0), names(&menu));
    }

    #[test]
    fn the_filtered_rows_promote_their_own_top_three() {
        // The app filters the menu first, so `d` (only fourth overall) is the
        // one to promote among what was actually matched.
        let store = store(&[
            ("a", 100, NOW),
            ("b", 90, NOW),
            ("c", 80, NOW),
            ("d", 70, NOW),
            ("e", 1, NOW),
        ]);
        assert_eq!(ordered(&["e", "d"], &store, TOP), names(&["d", "e"]));
        assert_eq!(
            ordered(&["x", "e", "y", "d"], &store, TOP),
            names(&["d", "e", "x", "y"])
        );
    }

    #[test]
    fn an_old_use_scores_below_a_recent_one() {
        // Twelve uses a month ago weigh less than one use today.
        let store = store(&[("old", 12, NOW - 28. * DAY_MS), ("new", 1, NOW)]);
        assert_eq!(
            ordered(&["old", "new"], &store, TOP),
            names(&["new", "old"])
        );
    }
}
