//! Discord's local Rich Presence IPC, which Phoenix serves on `discord-ipc-N`
//! sockets: a handshake, then `SET_ACTIVITY` commands.

use std::{
   io::{
      Read,
      Write,
   },
   os::unix::net::UnixStream,
   path::PathBuf,
   time::Duration,
};

use serde_json::{
   Value,
   json,
};

use crate::steam::{
   frame_header,
   ipc_frame,
};

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const TIMEOUT: Duration = Duration::from_secs(5);
/// Frames read while waiting for one answer, since Discord may send events too.
const READS_PER_ANSWER: usize = 8;
/// `discord-ipc-N` sockets looked at in each directory.
const SOCKETS: u8 = 10;

pub struct Connection {
   stream:   UnixStream,
   nonce:    u64,
   /// The account this socket belongs to, as the handshake's READY says.
   pub user: Option<u64>,
}

/// Where Discord's sockets are: the runtime directory, then the temp ones.
#[must_use]
pub fn default_directories() -> Vec<PathBuf> {
   let mut dirs = Vec::new();
   for key in ["XDG_RUNTIME_DIR", "TMPDIR"] {
      if let Some(dir) = std::env::var_os(key).filter(|dir| !dir.is_empty()) {
         dirs.push(PathBuf::from(dir));
      }
   }
   dirs.push(PathBuf::from("/tmp"));
   dirs.dedup();
   dirs
}

fn read_frame(stream: &mut UnixStream) -> Result<(u32, Value), String> {
   let mut header = [0_u8; 8];
   stream
      .read_exact(&mut header)
      .map_err(|err| format!("reading a frame: {err}"))?;
   let (opcode, length) = frame_header(header).ok_or("an oversized frame")?;
   let mut body = vec![0_u8; length];
   stream
      .read_exact(&mut body)
      .map_err(|err| format!("reading a frame: {err}"))?;
   let value =
      serde_json::from_slice(&body).map_err(|err| format!("a frame that is not JSON: {err}"))?;
   Ok((opcode, value))
}

impl Connection {
   /// Connects to the first socket of `user`'s account, or of any account when
   /// `user` is `None`.
   pub fn connect(client_id: &str, dirs: &[PathBuf], user: Option<u64>) -> Result<Self, String> {
      let mut last = "no discord-ipc socket found".to_owned();
      for dir in dirs {
         for number in 0..SOCKETS {
            let socket = dir.join(format!("discord-ipc-{number}"));
            if !socket.exists() {
               continue;
            }
            match Self::open(client_id, &socket) {
               Ok(connection) if user.is_none() || connection.user == user => {
                  return Ok(connection);
               },
               Ok(_) => last = format!("discord-ipc-{number} belongs to another account"),
               Err(why) => last = format!("discord-ipc-{number}: {why}"),
            }
         }
      }
      Err(last)
   }

   fn open(client_id: &str, socket: &PathBuf) -> Result<Self, String> {
      let mut stream = UnixStream::connect(socket).map_err(|err| err.to_string())?;
      stream
         .set_read_timeout(Some(TIMEOUT))
         .map_err(|err| err.to_string())?;
      stream
         .set_write_timeout(Some(TIMEOUT))
         .map_err(|err| err.to_string())?;
      let hello = json!({ "v": 1, "client_id": client_id }).to_string();
      stream
         .write_all(&ipc_frame(HANDSHAKE, &hello))
         .map_err(|err| format!("handshake: {err}"))?;
      let (opcode, ready) = read_frame(&mut stream)?;
      if opcode == CLOSE {
         return Err(format!(
            "refused the handshake: {}",
            ready["message"].as_str().unwrap_or("no reason")
         ));
      }
      if opcode != FRAME || ready["evt"].as_str() != Some("READY") {
         return Err("the handshake was not answered with READY".to_owned());
      }
      let user = ready["data"]["user"]["id"]
         .as_str()
         .and_then(|id| id.parse().ok());
      Ok(Self {
         stream,
         nonce: 0,
         user,
      })
   }

   /// Sets the activity for process `pid` (`activity` is its JSON), or clears
   /// it.
   pub fn set_activity(&mut self, pid: u32, activity: Option<&str>) -> Result<(), String> {
      self.nonce += 1;
      let nonce = self.nonce.to_string();
      let activity = match activity {
         Some(text) => {
            serde_json::from_str::<Value>(text)
               .map_err(|err| format!("the activity is not JSON: {err}"))?
         },
         None => Value::Null,
      };
      let command = json!({
          "cmd": "SET_ACTIVITY",
          "args": { "pid": pid, "activity": activity },
          "nonce": nonce,
      })
      .to_string();
      self
         .stream
         .write_all(&ipc_frame(FRAME, &command))
         .map_err(|err| format!("sending the activity: {err}"))?;
      for _ in 0..READS_PER_ANSWER {
         let (opcode, answer) = read_frame(&mut self.stream)?;
         if opcode == CLOSE {
            return Err(format!(
               "closed: {}",
               answer["message"].as_str().unwrap_or("no reason")
            ));
         }
         if answer["nonce"].as_str() != Some(nonce.as_str()) {
            continue;
         }
         if answer["evt"].as_str() == Some("ERROR") {
            return Err(format!(
               "Discord refused the activity: {}",
               answer["data"]["message"].as_str().unwrap_or("no reason")
            ));
         }
         return Ok(());
      }
      Err("no answer to the activity".to_owned())
   }
}
