//! Shrinks an attach snapshot that would not fit in one frame: a long session (thousands of commands) can pass the
//! frame limit even though each output is already capped. Only the copy sent to the frontend shrinks; the session keeps
//! its items whole.

use serde_json::Value;
use vcx_proto::Object;

/// What an old command keeps of its output once the snapshot is too large: its end, as the transcript shows.
const SHORT_OUTPUT_CHARS: usize = 2_048;
/// What each old command, output and diff keeps when short outputs are not enough (tens of thousands of commands), one
/// pass over the conversation per length.
const TIGHT_CHARS: [usize; 2] = [256, 32];
const CUT_MARK: &str = "[Earlier output cut so this long conversation fits in its window.]\n";
/// The structured copy of a command no frontend reads, dropped first.
const UNREAD_KEYS: [&str; 1] = ["commandActions"];
const OUTPUT_KEY: &str = "aggregatedOutput";
const COMMAND_KEY: &str = "command";
const DIFF_KEY: &str = "diff";

fn size(value: &impl serde::Serialize) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |data| data.len())
}

fn items(state: &mut Object) -> impl Iterator<Item = &mut Object> {
    let rows = state.get_mut("rows").and_then(Value::as_array_mut).into_iter().flatten();
    rows.filter_map(|row| row.get_mut("items")).filter_map(Value::as_array_mut).flatten().filter_map(Value::as_object_mut)
}

/// Brings `state` under `limit` bytes when it can: unread keys go first, then old outputs are cut, then old
/// commands and diffs with them, oldest first each time. Messages are never cut.
pub fn fit(state: &mut Object, limit: usize) {
    let mut total = size(state);
    if total <= limit {
        return;
    }
    let shrink = |item: &mut Object, cut: &dyn Fn(&mut Object), total: &mut usize| {
        let before = size(item);
        cut(item);
        *total = (*total + size(item)).saturating_sub(before);
    };
    for item in items(state) {
        shrink(item, &drop_unread, &mut total);
    }
    for item in items(state) {
        if total <= limit {
            return;
        }
        shrink(item, &|item| cut_start(item, OUTPUT_KEY, SHORT_OUTPUT_CHARS), &mut total);
    }
    for chars in TIGHT_CHARS {
        for item in items(state) {
            if total <= limit {
                return;
            }
            shrink(item, &|item| tighten(item, chars), &mut total);
        }
    }
}

fn drop_unread(item: &mut Object) {
    for key in UNREAD_KEYS {
        item.remove(key);
    }
}

fn tighten(item: &mut Object, chars: usize) {
    cut_start(item, OUTPUT_KEY, chars);
    if let Some(Value::String(command)) = item.get_mut(COMMAND_KEY)
        && let Some((end, _)) = command.char_indices().nth(chars)
    {
        command.truncate(end);
        command.push('…');
    }
    for change in item.get_mut("changes").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        cut_start(change, DIFF_KEY, chars);
    }
}

/// Keeps the last `chars` characters of the text under `key`.
fn cut_start(object: &mut Object, key: &str, chars: usize) {
    let Some(Value::String(text)) = object.get(key) else { return };
    let whole = text.strip_prefix(CUT_MARK).unwrap_or(text);
    let extra = whole.chars().count().saturating_sub(chars);
    // Cutting less than the mark adds would grow the text.
    if extra <= CUT_MARK.len() {
        return;
    }
    let kept = CUT_MARK.to_owned() + &whole.chars().skip(extra).collect::<String>();
    object.insert(key.into(), Value::String(kept));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(outputs: usize, chars: usize) -> Object {
        let items: Vec<Value> = (0..outputs).map(|index| json!({"id": format!("c{index}"), "type": "commandExecution", "commandActions": [{"type": "unknown"}], OUTPUT_KEY: "o".repeat(chars)})).collect();
        let rows: Vec<Value> = items.into_iter().map(|item| json!({"id": "R", "kind": "activity", "items": [item]})).collect();
        json!({"rows": rows}).as_object().cloned().unwrap()
    }

    fn output(state: &Object, row: usize) -> &str {
        state["rows"][row]["items"][0][OUTPUT_KEY].as_str().unwrap()
    }

    #[test]
    fn leaves_a_snapshot_under_the_limit_untouched() {
        let mut snapshot = state(3, 10_000);
        let before = snapshot.clone();

        fit(&mut snapshot, usize::MAX);

        assert_eq!(snapshot, before);
    }

    #[test]
    fn cuts_the_oldest_outputs_first_until_it_fits() {
        let mut snapshot = state(10, 10_000);
        let limit = size(&snapshot) - 25_000;

        fit(&mut snapshot, limit);

        assert!(size(&snapshot) <= limit);
        assert!(snapshot["rows"][0]["items"][0].get("commandActions").is_none());
        assert!(output(&snapshot, 0).starts_with(CUT_MARK));
        assert_eq!(output(&snapshot, 9).len(), 10_000);
    }

    #[test]
    fn leaves_an_output_the_mark_would_lengthen() {
        let mut snapshot = state(1, SHORT_OUTPUT_CHARS + 1);
        let limit = size(&snapshot) - 100;

        fit(&mut snapshot, limit);

        assert!(size(&snapshot) <= limit);
    }

    #[test]
    fn cuts_old_commands_and_diffs_when_short_outputs_are_not_enough() {
        let command = |id: &str| json!({"id": id, "type": "commandExecution", "command": "é".repeat(5_000), OUTPUT_KEY: "o".repeat(10_000)});
        let edit = json!({"id": "e", "type": "fileChange", "changes": [{"path": "/a", "diff": "d".repeat(5_000)}]});
        let message = json!({"id": "m", "type": "agentMessage", "text": "t".repeat(5_000)});
        let mut snapshot = json!({"rows": [{"id": "R", "items": [command("old"), edit, message, command("new")]}]}).as_object().cloned().unwrap();
        let limit = 20_000;

        fit(&mut snapshot, limit);

        let items = &snapshot["rows"][0]["items"];
        assert!(size(&snapshot) <= limit);
        assert_eq!(items[0]["command"].as_str().unwrap().chars().count(), TIGHT_CHARS[0] + 1);
        assert_eq!(items[0][OUTPUT_KEY].as_str().unwrap().matches(CUT_MARK).count(), 1);
        assert!(items[1]["changes"][0]["diff"].as_str().unwrap().starts_with(CUT_MARK));
        assert_eq!(items[2]["text"].as_str().unwrap().len(), 5_000);
        assert_eq!(items[3]["command"].as_str().unwrap().chars().count(), 5_000);
    }

    /// `VCX_FIT_RECORD=<record.json> cargo test -p vcx-worker fits_a_saved_record -- --ignored`
    #[test]
    #[ignore = "reads a real saved conversation"]
    fn fits_a_saved_record() {
        let data = std::fs::read(std::env::var("VCX_FIT_RECORD").unwrap()).unwrap();
        let mut snapshot: Object = serde_json::from_slice(&data).unwrap();
        let limit = vcx_proto::frame::MAX_FRAME_BYTES - 65_536;

        let started = std::time::Instant::now();
        fit(&mut snapshot, limit);

        println!("{} -> {} bytes in {:?}", data.len(), size(&snapshot), started.elapsed());
        assert!(size(&snapshot) <= limit);
    }
}
