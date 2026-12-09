//! `hoard_core::api::OPERATIONS` and `NOT_HERE` together are exactly the operations of
//! `crates/hoard-api/openapi.json`: an endpoint added to the server without a client
//! call, or an exclusion naming nothing, fails here.

use std::collections::BTreeSet;

use hoard_core::api::{NOT_HERE, OPERATIONS};

fn documented() -> BTreeSet<String> {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../hoard-api/openapi.json"
    ))
    .expect("the OpenAPI document is checked in");
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut ids = BTreeSet::new();
    for (_path, methods) in document["paths"].as_object().unwrap() {
        for (_method, operation) in methods.as_object().unwrap() {
            ids.insert(operation["operationId"].as_str().unwrap().to_owned());
        }
    }
    ids
}

#[test]
fn every_documented_operation_is_called_or_handed_to_a_slice() {
    let covered: BTreeSet<String> = OPERATIONS
        .iter()
        .copied()
        .chain(NOT_HERE.iter().map(|(id, _)| *id))
        .map(str::to_owned)
        .collect();
    let documented = documented();
    let missing: Vec<_> = documented.difference(&covered).collect();
    let unknown: Vec<_> = covered.difference(&documented).collect();
    assert!(
        missing.is_empty(),
        "in openapi.json but neither in OPERATIONS nor in NOT_HERE: {missing:?}"
    );
    assert!(
        unknown.is_empty(),
        "in OPERATIONS or NOT_HERE but not in openapi.json: {unknown:?}"
    );
}

#[test]
fn no_operation_is_listed_twice() {
    let all: Vec<&str> = OPERATIONS
        .iter()
        .copied()
        .chain(NOT_HERE.iter().map(|(id, _)| *id))
        .collect();
    let distinct: BTreeSet<_> = all.iter().collect();
    assert_eq!(all.len(), distinct.len());
}
