//! A compiler for tests: it builds a small module named for the source's component, or refuses
//! a source marked broken, and counts its calls.

#![allow(dead_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use slides_components::{Diagnostic, component_tag};
use stagepack_studio::builds::Compile;

/// A module that calls itself `tag`, and renders a line of text.
pub fn module(tag: &str) -> Vec<u8> {
    let schema = format!(r#"{{"name":"{tag}","props":[],"children":false}}"#);
    let answer = r#"{"element":{"Text":{"text":"built","size":null,"bold":false,"color":null}},"animated":false}"#;
    let packed = |at: u64, text: &str| ((at << 32) | text.len() as u64) as i64;
    let data = |at: u32, text: &str| {
        let escaped: String = text.bytes().map(|byte| format!("\\{byte:02x}")).collect();
        format!(r#"(data (i32.const {at}) "{escaped}")"#)
    };
    let text = format!(
        r#"(module
  (memory (export "memory") 8)
  (global $heap (mut i32) (i32.const 262144))
  {}
  {}
  (func (export "abi_version") (result i32) (i32.const 1))
  (func (export "alloc") (param $len i32) (result i32)
    (local $at i32)
    (local.set $at (global.get $heap))
    (global.set $heap (i32.add (global.get $heap) (local.get $len)))
    (local.get $at))
  (func (export "schema") (result i64) (i64.const {}))
  (func (export "render") (param $ptr i32) (param $len i32) (result i64) (i64.const {})))"#,
        data(1024, &schema),
        data(8192, answer),
        packed(1024, &schema),
        packed(8192, answer),
    );
    wat::parse_str(&text).unwrap_or_else(|error| panic!("{error}\n{text}"))
}

/// A compiler that counts its calls, refuses a source marked broken, and otherwise gives a
/// module named for the source's component.
pub fn fake_compiler() -> (Compile, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let compile: Compile = Arc::new(move |file: &str, source: &str| {
        counted.fetch_add(1, Ordering::SeqCst);
        if source.contains("// broken") {
            return Err(vec![Diagnostic {
                file: file.to_string(),
                line: 12,
                message: "expected `;`".to_string(),
            }]);
        }
        Ok(module(&component_tag(source).expect("a component")))
    });
    (compile, calls)
}

