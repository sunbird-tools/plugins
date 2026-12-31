//! Host tests for the modules that do not touch Sunbird. The SDK's allocator
//! does not build off wasm, so the library cannot be a test target; this one
//! compiles those modules by path instead.

// Only the tests call into the modules here, so most of each looks unused.
#![allow(dead_code)]

#[path = "../src/dates.rs"] mod dates;
#[path = "../src/markup.rs"] mod markup;
#[path = "../src/text.rs"] mod text;
