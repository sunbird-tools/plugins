//! A fake Discord that speaks the local IPC protocol, for the tests.

#![allow(dead_code, reason = "each test file uses some of this")]

use std::{
   fs,
   io::{
      Read,
      Write,
   },
   os::unix::net::{
      UnixListener,
      UnixStream,
   },
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      Mutex,
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use serde_json::{
   Value,
   json,
};
use steam_presence_native::steam::ipc_frame;

pub struct TempDir(pub PathBuf);

impl TempDir {
   pub fn new(name: &str) -> Self {
      let dir = std::env::temp_dir().join(format!("sp-{}-{name}", std::process::id()));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).unwrap();
      Self(dir)
   }
}

impl Drop for TempDir {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

/// What a fake socket saw: each `SET_ACTIVITY`'s activity as JSON text.
#[derive(Clone, Default)]
pub struct Seen {
   sets:       Arc<Mutex<Vec<String>>>,
   handshakes: Arc<Mutex<usize>>,
}

impl Seen {
   pub fn sets(&self) -> Vec<String> {
      self.sets.lock().unwrap().clone()
   }

   pub fn handshakes(&self) -> usize {
      *self.handshakes.lock().unwrap()
   }
}

fn read_frame(stream: &mut UnixStream) -> Option<(u32, Value)> {
   let mut header = [0_u8; 8];
   stream.read_exact(&mut header).ok()?;
   let opcode = u32::from_le_bytes(header[..4].try_into().unwrap());
   let length = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
   let mut body = vec![0_u8; length];
   stream.read_exact(&mut body).ok()?;
   Some((opcode, serde_json::from_slice(&body).ok()?))
}

/// A fake `discord-ipc-<number>` for account `user`. With `hang_up_after_first`
/// it closes the connection after answering its first activity.
pub fn serve(dir: &Path, number: u8, user: &str, hang_up_after_first: bool) -> Seen {
   let listener = UnixListener::bind(dir.join(format!("discord-ipc-{number}"))).unwrap();
   let seen = Seen::default();
   let record = seen.clone();
   let user = user.to_owned();
   thread::spawn(move || {
      for stream in listener.incoming() {
         let Ok(mut stream) = stream else {
            continue;
         };
         if read_frame(&mut stream).is_none() {
            continue;
         }
         *record.handshakes.lock().unwrap() += 1;
         let ready = json!({
             "cmd": "DISPATCH",
             "evt": "READY",
             "data": { "v": 1, "user": { "id": user } },
             "nonce": null,
         });
         if stream.write_all(&ipc_frame(1, &ready.to_string())).is_err() {
            continue;
         }
         while let Some((_, command)) = read_frame(&mut stream) {
            if command["cmd"] != "SET_ACTIVITY" {
               continue;
            }
            record
               .sets
               .lock()
               .unwrap()
               .push(command["args"]["activity"].to_string());
            let answer = json!({
                "cmd": "SET_ACTIVITY",
                "evt": null,
                "data": null,
                "nonce": command["nonce"],
            });
            if stream
               .write_all(&ipc_frame(1, &answer.to_string()))
               .is_err()
            {
               break;
            }
            if hang_up_after_first && record.sets.lock().unwrap().len() == 1 {
               break;
            }
         }
      }
   });
   seen
}

pub fn wait_until(mut condition: impl FnMut() -> bool) {
   let deadline = Instant::now() + Duration::from_secs(5);
   while !condition() {
      assert!(Instant::now() < deadline, "timed out waiting");
      thread::sleep(Duration::from_millis(20));
   }
}
