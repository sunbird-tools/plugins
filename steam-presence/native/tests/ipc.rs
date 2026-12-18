//! The worker against a fake Discord that speaks the local IPC protocol.
#![cfg(target_os = "linux")]

mod common;

use std::{
   path::Path,
   thread,
   time::Duration,
};

use common::{
   TempDir,
   serve,
   wait_until,
};
use steam_presence_native::worker::{
   Config,
   Worker,
};

fn worker_with_idle(dir: &Path, idle: Duration) -> Worker {
   Worker::start(Config {
      client_id: "1".to_owned(),
      dirs: vec![dir.to_owned()],
      retry: Duration::from_millis(100),
      idle,
   })
}

/// Does not resend on its own, so a test sees exactly what it asked for.
fn worker(dir: &Path) -> Worker {
   worker_with_idle(dir, Duration::from_secs(3600))
}

/// Shows the same activity again every 100 ms while nothing changes.
fn worker_resending(dir: &Path) -> Worker {
   worker_with_idle(dir, Duration::from_millis(100))
}

#[test]
fn an_activity_is_shown_and_then_taken_down() {
   let dir = TempDir::new("show-clear");
   let seen = serve(&dir.0, 0, "111", false);
   let worker = worker(&dir.0);
   worker.show(Some((Some(111), r#"{"details":"A"}"#.to_owned())));
   wait_until(|| seen.sets() == [r#"{"details":"A"}"#]);
   worker.show(None);
   wait_until(|| seen.sets().len() == 2);
   assert_eq!(seen.sets()[1], "null");
   assert!(worker.status_json().contains("\"connected\":true"));
   worker.stop();
}

#[test]
fn nothing_is_sent_while_nothing_is_shown() {
   let dir = TempDir::new("idle");
   let seen = serve(&dir.0, 0, "111", false);
   let worker = worker(&dir.0);
   worker.show(None);
   thread::sleep(Duration::from_millis(400));
   assert_eq!(seen.handshakes(), 0, "no game, so no reason to connect");
   worker.stop();
}

#[test]
fn the_socket_of_the_asked_for_account_is_used() {
   let dir = TempDir::new("accounts");
   let first = serve(&dir.0, 0, "111", false);
   let second = serve(&dir.0, 1, "222", false);
   let worker = worker(&dir.0);
   worker.show(Some((Some(222), r#"{"details":"B"}"#.to_owned())));
   wait_until(|| second.sets() == [r#"{"details":"B"}"#]);
   assert!(first.sets().is_empty(), "the other account must not get it");
   worker.stop();
}

#[test]
fn switching_account_moves_the_activity() {
   let dir = TempDir::new("switch");
   let first = serve(&dir.0, 0, "111", false);
   let second = serve(&dir.0, 1, "222", false);
   let worker = worker(&dir.0);
   worker.show(Some((Some(111), r#"{"details":"A"}"#.to_owned())));
   wait_until(|| first.sets() == [r#"{"details":"A"}"#]);
   worker.show(Some((Some(222), r#"{"details":"A"}"#.to_owned())));
   wait_until(|| second.sets() == [r#"{"details":"A"}"#]);
   worker.stop();
}

#[test]
fn a_dropped_connection_is_reopened_and_the_activity_shown_again() {
   let dir = TempDir::new("reconnect");
   let seen = serve(&dir.0, 0, "111", true);
   let worker = worker(&dir.0);
   worker.show(Some((Some(111), r#"{"details":"A"}"#.to_owned())));
   wait_until(|| seen.sets().len() == 1);
   // The fake hung up. The next change finds the connection dead and
   // reconnects.
   worker.show(Some((Some(111), r#"{"details":"B"}"#.to_owned())));
   wait_until(|| seen.sets().contains(&r#"{"details":"B"}"#.to_owned()));
   assert!(seen.handshakes() >= 2);
   worker.stop();
}

#[test]
fn stopping_takes_the_presence_down() {
   let dir = TempDir::new("stop");
   let seen = serve(&dir.0, 0, "111", false);
   let worker = worker(&dir.0);
   worker.show(Some((Some(111), r#"{"details":"A"}"#.to_owned())));
   wait_until(|| seen.sets().len() == 1);
   worker.stop();
   wait_until(|| seen.sets().len() == 2);
   assert_eq!(seen.sets()[1], "null");
}

#[test]
fn with_no_discord_the_error_is_reported_and_retried() {
   let dir = TempDir::new("none");
   let worker = worker(&dir.0);
   worker.show(Some((None, r#"{"details":"A"}"#.to_owned())));
   wait_until(|| worker.status_json().contains("no discord-ipc socket found"));
   // Discord shows up later: the activity is shown without being asked again.
   let seen = serve(&dir.0, 0, "111", false);
   wait_until(|| seen.sets() == [r#"{"details":"A"}"#]);
   worker.stop();
}

#[test]
fn a_socket_that_dies_on_its_own_is_noticed_and_the_activity_shown_again() {
   let dir = TempDir::new("dies");
   // The fake closes the connection right after the first activity, with no new
   // command arriving afterwards: the worker has to notice by itself.
   let seen = serve(&dir.0, 0, "111", true);
   let worker = worker_resending(&dir.0);
   worker.show(Some((Some(111), r#"{"details":"A"}"#.to_owned())));
   wait_until(|| seen.sets() == [r#"{"details":"A"}"#, r#"{"details":"A"}"#]);
   assert!(seen.handshakes() >= 2, "it must have connected again");
   worker.stop();
}
