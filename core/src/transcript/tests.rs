use serde_json::{Value, json};

use super::*;

fn line(id: &str, content: Value, usage: Value) -> Value {
    json!({ "type": "assistant", "timestamp": "2026-11-15T19:45:55.123Z", "message": { "id": id, "model": "claude-x", "content": content, "usage": usage } })
}

fn text(t: &str) -> Value {
    json!([{ "type": "text", "text": t }])
}

#[test]
fn an_answer_s_usage() {
    let usage = json!({ "input_tokens": 3, "cache_creation_input_tokens": 100, "cache_read_input_tokens": 50, "output_tokens": 7, "cache_creation": { "ephemeral_1h_input_tokens": 40 }, "speed": "fast" });
    let v = line("m1", text("Hi."), usage);
    let a = answer(&v).unwrap();
    assert_eq!(a.usage, Usage { input: 3, cache_write: 100, cache_write_1h: 40, cache_read: 50, output: 7 });
    assert_eq!((a.id, a.model, a.at, a.fast), ("m1", Some("claude-x"), Some(1_794_771_955), true));
    assert_eq!(a.priced_as().as_deref(), Some("claude-x fast"));
    assert_eq!(a.usage.shown(), 110);
    let synthetic = json!({ "type": "assistant", "message": { "model": "<synthetic>", "usage": {} } });
    assert_eq!(answer(&synthetic).unwrap().model, None);
    assert!(answer(&json!({ "type": "user", "message": { "usage": {} } })).is_none());
    assert!(answer(&json!({ "type": "assistant", "message": {} })).is_none());
}

#[test]
fn an_answer_written_again_counts_once_its_last_copy() {
    let mut by = ByMessage::default();
    let usage = |output: u64| json!({ "input_tokens": 10, "output_tokens": output });
    let (a, b, c) = (line("m1", text("a"), usage(5)), line("m1", json!([{ "type": "tool_use" }]), usage(5)), line("m2", text("b"), usage(2)));
    let mut sum = Usage::default();
    for v in [&a, &b, &c] {
        sum.add(&by.take(&answer(v).unwrap()));
    }
    assert_eq!((sum.input, sum.output), (20, 7), "copies alike: the first one counts");
    // A copy that says more: what it has more counts.
    let mut by = ByMessage::default();
    let mut sum = Usage::default();
    for v in [line("m1", text("a"), usage(5)), line("m1", text("b"), usage(9))] {
        sum.add(&by.take(&answer(&v).unwrap()));
    }
    assert_eq!((sum.input, sum.output), (10, 9));
    // A copy that says less counts nothing, and the one after it only what it has beyond the most counted.
    let mut by = ByMessage::default();
    let mut sum = Usage::default();
    for v in [line("m1", text("a"), usage(10)), line("m1", text("b"), usage(5)), line("m1", text("c"), usage(12))] {
        sum.add(&by.take(&answer(&v).unwrap()));
    }
    assert_eq!((sum.input, sum.output), (10, 12));
}

#[test]
fn the_last_answer_joins_its_parts_and_knows_what_came_after() {
    let none = json!({});
    let mut last = LastAnswer::default();
    for v in [
        json!({ "type": "user", "message": { "content": "Fix the login." } }),
        line("m1", json!([{ "type": "text", "text": "Looking." }, { "type": "tool_use" }]), none.clone()),
        json!({ "type": "user", "message": { "content": [{ "type": "tool_result" }] } }),
        line("m2", text("Fixed the login."), none.clone()),
        line("m2", text("Tests pass."), none.clone()),
        json!({ "type": "assistant", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "A subagent's." }] } }),
        json!({ "type": "user", "isMeta": true, "message": { "content": "<command output>" } }),
    ] {
        last.take(&v);
    }
    assert_eq!(last.of_turn().as_deref(), Some("Fixed the login.\nTests pass."));
    assert_eq!(last.latest().as_deref(), Some("Fixed the login.\nTests pass."));
    // A tool after it: not the turn's end, still the latest words.
    last.take(&line("m3", json!([{ "type": "tool_use" }]), none.clone()));
    assert_eq!(last.of_turn(), None);
    assert_eq!(last.latest().as_deref(), Some("Fixed the login.\nTests pass."));
    // A part after a tool call of the same answer starts anew.
    last.take(&line("m3", text("Done."), none.clone()));
    assert_eq!(last.of_turn().as_deref(), Some("Done."));
    last.take(&json!({ "type": "user", "message": { "content": "And now?" } }));
    assert_eq!((last.of_turn(), last.latest().as_deref()), (None, Some("Done.")));
}
