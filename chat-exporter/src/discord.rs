//! Reading from Discord, at a pace it is happy with.

use std::cell::Cell;

use serde_json::Value;
use transcript::lang::Lang;

use crate::{
   sunbird::plugin::{
      discord::{
         RequestError,
         get,
      },
      files::FileError,
      host::{
         now,
         sleep,
      },
   },
   words::Words as _,
};

/// Why an export ended early.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
   Stopped,
   NotSignedIn,
   /// Discord's answer was this status.
   Status(u16),
   Offline,
   /// There is nothing in this place to export.
   Empty,
   /// The user closed the window that asks where the file goes.
   NoPlace,
   Save(FileError),
}

impl Fail {
   pub fn text(&self, lang: Lang) -> String {
      match self {
         Self::Stopped | Self::NoPlace => lang.stopped().to_owned(),
         Self::NotSignedIn => lang.not_signed_in().to_owned(),
         Self::Status(403) => lang.no_access().to_owned(),
         Self::Status(404) => lang.gone().to_owned(),
         Self::Status(status) => format!("Discord: HTTP {status}"),
         Self::Offline => lang.offline().to_owned(),
         Self::Empty => lang.nothing_here().to_owned(),
         Self::Save(FileError::AlreadyExists) => lang.name_taken().to_owned(),
         Self::Save(FileError::Dialog) => lang.no_window().to_owned(),
         Self::Save(_) => lang.cant_save().to_owned(),
      }
   }
}

/// The shortest time between two requests, in milliseconds. Discord's own
/// client scrolls through a channel about this fast.
const GAP: u64 = 350;
const TRIES: u32 = 6;

thread_local! {
   /// When the next request may go out.
   static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// The body of a successful read. Waits out rate limits and tries again after
/// hiccups.
pub async fn read(path: &str) -> Result<String, Fail> {
   let mut last = Fail::Offline;
   for attempt in 0..TRIES {
      let start = NEXT.get().max(now());
      NEXT.set(start + GAP);
      let wait = start.saturating_sub(now());
      if wait > 0 {
         sleep(u32::try_from(wait).unwrap_or(u32::MAX)).await;
      }
      let pause = match get(path.to_owned()).await {
         Ok(answer) if (200..300).contains(&answer.status) => return Ok(answer.body),
         Ok(answer) if answer.status == 429 => {
            let body: Value = serde_json::from_str(&answer.body).unwrap_or_default();
            let secs = body["retry_after"]
               .as_f64()
               .unwrap_or(2.0)
               .clamp(0.5, 120.0);
            last = Fail::Status(429);
            #[expect(
               clippy::cast_possible_truncation,
               clippy::cast_sign_loss,
               reason = "at most two minutes"
            )]
            let ms = (secs * 1000.0) as u32;
            ms + 250
         },
         Ok(answer) if answer.status >= 500 => {
            last = Fail::Status(answer.status);
            1000 << attempt.min(4)
         },
         Ok(answer) => return Err(Fail::Status(answer.status)),
         Err(RequestError::NoSessionYet) => return Err(Fail::NotSignedIn),
         Err(RequestError::BadPath) => return Err(Fail::Status(404)),
         Err(RequestError::Network) => {
            last = Fail::Offline;
            1000 << attempt.min(4)
         },
      };
      NEXT.set(NEXT.get().max(now() + u64::from(pause)));
   }
   Err(last)
}

pub async fn value(path: &str) -> Result<Value, Fail> {
   let body = read(path).await?;
   serde_json::from_str(&body).map_err(|_| Fail::Offline)
}
