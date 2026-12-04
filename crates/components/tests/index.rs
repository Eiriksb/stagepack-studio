//! What a talk's index of builds holds, as JSON.

use slides_components::{BuildEntry, BuildIndex, Origin};

#[test]
fn an_entry_with_an_origin_round_trips() {
    let entry = BuildEntry {
        tag: "Chip".into(),
        file: "chip".into(),
        source_hash: "a".repeat(64),
        origin: Some(Origin { library: "0123456789abcdef0123456789abcdef".into(), name: "Chip".into(), source_hash: "b".repeat(64) }),
    };
    let index = BuildIndex { format: 1, components: vec![entry] };
    let json = serde_json::to_string(&index).unwrap();
    assert!(json.contains("\"origin\""), "{json}");
    assert_eq!(serde_json::from_str::<BuildIndex>(&json).unwrap(), index);
}

#[test]
fn an_entry_without_an_origin_reads_and_writes_back_without_one() {
    let entry: BuildEntry = serde_json::from_str(r#"{"tag":"A","file":"a","source_hash":"x"}"#).unwrap();
    assert_eq!(entry.origin, None);
    let json = serde_json::to_string(&entry).unwrap();
    assert!(!json.contains("origin"), "{json}");
    assert_eq!(json, r#"{"tag":"A","file":"a","source_hash":"x"}"#);
}
