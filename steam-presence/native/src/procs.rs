//! Finds the Steam games running on this machine from `/proc`.

use std::{
   fs,
   io::Read,
};

use crate::steam::{
   app_id_of,
   is_infrastructure,
};

/// More of a process's environment than any game's is never read.
const ENVIRON_LIMIT: u64 = 4 * 1024 * 1024;

fn read_limited(path: &str) -> Option<Vec<u8>> {
   let mut bytes = Vec::new();
   fs::File::open(path)
      .ok()?
      .take(ENVIRON_LIMIT)
      .read_to_end(&mut bytes)
      .ok()?;
   Some(bytes)
}

/// Steam app ids of the games running now, the longest running first, each
/// once. A process that cannot be read (another user's, or gone) is skipped.
#[must_use]
pub fn running_games() -> Vec<String> {
   let Ok(dir) = fs::read_dir("/proc") else {
      return Vec::new();
   };
   let mut pids = dir
      .filter_map(Result::ok)
      .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
      .collect::<Vec<_>>();
   // Pids grow with start time, which is good enough for "longest running".
   pids.sort_unstable();
   let mut games = Vec::new();
   for pid in pids {
      let Some(app_id) = read_limited(&format!("/proc/{pid}/environ"))
         .as_deref()
         .and_then(app_id_of)
      else {
         continue;
      };
      let Some(cmdline) = read_limited(&format!("/proc/{pid}/cmdline")) else {
         continue;
      };
      if is_infrastructure(&cmdline) || games.contains(&app_id) {
         continue;
      }
      games.push(app_id);
   }
   games
}
