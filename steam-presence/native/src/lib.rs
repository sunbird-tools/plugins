//! The native helper of the steam-presence plugin, loaded through Sunbird's
//! `native` grant. It exports what the plugin calls:
//!
//! - `steam_running_games`: the Steam app ids of the games running now, as a
//!   JSON array of strings
//! - `steam_set_activity`: `{"user":<id or null>,"activity":<object or null>}`,
//!   shows the activity on that account, or takes it down with `null`
//! - `steam_status`: what the connection to Discord last did, as JSON
//!
//! The Sunbird contract: `sunbird_native_init` starts it,
//! `sunbird_native_unload` takes the presence down and ends its thread.
//!
//! It finds games in `/proc` and so is built for Linux only; elsewhere the
//! crate is empty and the plugin does not offer itself.
#![cfg(target_os = "linux")]

pub mod ipc;
pub mod procs;
#[path = "../../src/steam.rs"] pub mod steam;
pub mod worker;

use std::{
   ffi::c_void,
   sync::{
      Mutex,
      PoisonError,
   },
   time::Duration,
};

use serde_json::Value;
use worker::{
   Config,
   Worker,
};

/// The Discord application the presence is published as.
const APPLICATION_ID: &str = "1372662863755218944";

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

type Reply = unsafe extern "C" fn(slot: *mut c_void, bytes: *const u8, len: usize);

fn with_worker<T>(use_worker: impl FnOnce(&Worker) -> T) -> Option<T> {
   WORKER
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .as_ref()
      .map(use_worker)
}

/// Answers a call with `text`.
///
/// # Safety
/// `reply` and `slot` are what Sunbird passed to the export.
unsafe fn answer(reply: Reply, slot: *mut c_void, text: &str) {
   // SAFETY: forwarded from the caller; `text` is readable for its length.
   unsafe { reply(slot, text.as_ptr(), text.len()) };
}

/// # Safety
/// Called by Sunbird once, with its `Api`, which this does not use.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_init(_api: *const c_void) -> i32 {
   let mut worker = WORKER.lock().unwrap_or_else(PoisonError::into_inner);
   if worker.is_none() {
      *worker = Some(Worker::start(Config {
         client_id: APPLICATION_ID.to_owned(),
         dirs:      ipc::default_directories(),
         retry:     Duration::from_secs(5),
         idle:      Duration::from_secs(30),
      }));
   }
   0
}

/// # Safety
/// Called by Sunbird when the plugin unloads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sunbird_native_unload() {
   let worker = WORKER.lock().unwrap_or_else(PoisonError::into_inner).take();
   if let Some(worker) = worker {
      worker.stop();
   }
}

/// # Safety
/// Called by Sunbird as `Call`: `reply` and `slot` are valid for one answer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn steam_running_games(
   _arg: *const u8,
   _len: usize,
   reply: Reply,
   slot: *mut c_void,
) {
   let ids = procs::running_games()
      .iter()
      .map(|id| steam::json_string(id))
      .collect::<Vec<_>>()
      .join(",");
   // SAFETY: forwarded from the caller.
   unsafe { answer(reply, slot, &format!("[{ids}]")) };
}

/// Reads `{"user":..,"activity":..}` into what the worker shows.
fn parse_request(arg: &[u8]) -> Result<Option<worker::Shown>, String> {
   let request: Value = serde_json::from_slice(arg).map_err(|err| format!("not JSON: {err}"))?;
   let user = request.get("user").and_then(Value::as_u64);
   match request.get("activity") {
      Some(Value::Object(activity)) => {
         Ok(Some((user, Value::Object(activity.clone()).to_string())))
      },
      Some(Value::Null) | None => Ok(None),
      Some(_) => Err("activity is an object or null".to_owned()),
   }
}

/// # Safety
/// Called by Sunbird as `Call`: `arg` is readable for `len` bytes, and `reply`
/// and `slot` are valid for one answer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn steam_set_activity(
   arg: *const u8,
   len: usize,
   reply: Reply,
   slot: *mut c_void,
) {
   let bytes = if arg.is_null() {
      &[]
   } else {
      // SAFETY: the caller vouches for `len` readable bytes at `arg`.
      unsafe { std::slice::from_raw_parts(arg, len) }
   };
   let result = parse_request(bytes).and_then(|shown| {
      with_worker(|worker| worker.show(shown)).ok_or_else(|| "the helper is not running".to_owned())
   });
   let text = match result {
      Ok(()) => "ok".to_owned(),
      Err(why) => format!("error: {why}"),
   };
   // SAFETY: forwarded from the caller.
   unsafe { answer(reply, slot, &text) };
}

/// # Safety
/// Called by Sunbird as `Call`: `reply` and `slot` are valid for one answer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn steam_status(
   _arg: *const u8,
   _len: usize,
   reply: Reply,
   slot: *mut c_void,
) {
   let text = with_worker(Worker::status_json).unwrap_or_else(|| {
      "{\"connected\":false,\"shown\":false,\"last_error\":\"not running\"}".to_owned()
   });
   // SAFETY: forwarded from the caller.
   unsafe { answer(reply, slot, &text) };
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_request_with_an_activity_shows_it_for_the_account() {
      let shown = parse_request(br#"{"user":42,"activity":{"details":"Game"}}"#).unwrap();
      assert_eq!(shown, Some((Some(42), r#"{"details":"Game"}"#.to_owned())));
   }

   #[test]
   fn a_null_or_missing_activity_takes_the_presence_down() {
      assert_eq!(
         parse_request(br#"{"user":42,"activity":null}"#).unwrap(),
         None
      );
      assert_eq!(parse_request(br#"{"user":42}"#).unwrap(), None);
   }

   #[test]
   fn an_account_id_keeps_every_digit() {
      let shown = parse_request(br#"{"user":987654321098765432,"activity":{}}"#).unwrap();
      assert_eq!(shown.unwrap().0, Some(987_654_321_098_765_432));
   }

   #[test]
   fn nonsense_is_refused_not_acted_on() {
      assert!(parse_request(b"").is_err());
      assert!(parse_request(b"[1]").is_ok_and(|shown| shown.is_none()));
      assert!(parse_request(br#"{"activity":"text"}"#).is_err());
   }
}
