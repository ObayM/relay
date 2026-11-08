//! MIME parsing, sanitizing and snippets. See PLAN.md 7.10, 7.11 (subject_norm) and 7.19.
#![allow(dead_code, unused_imports)]

mod css;
mod decode;
mod headers;
mod parse;
mod sanitize;
mod snippet;

pub use decode::decode_transfer;
pub use headers::{Addr, Headers, parse_headers, subject_norm};
pub use parse::{Part, Parsed, parse};
pub use sanitize::{SanitizeCtx, sanitize};
pub use snippet::snippet;

pub const SANITIZER_VERSION: i64 = 1;

#[cfg(test)]
fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../../test/fixtures/mime/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    raw.replace("\r\n", "\n").replace('\n', "\r\n").into_bytes()
}
