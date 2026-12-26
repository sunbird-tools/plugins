//! The thread that owns the Discord connection, so a call from the plugin only
//! queues what to show and never waits on a socket.

use std::{
   path::PathBuf,
   process,
   sync::{
      Arc,
      Mutex,
      PoisonError,
      mpsc::{
         self,
         Receiver,
         RecvTimeoutError,
         Sender,
      },
   },
   thread::{
      self,
      JoinHandle,
   },
   time::Duration,
};

use crate::ipc::Connection;

pub struct Config {
   pub client_id: String,
   pub dirs:      Vec<PathBuf>,
   /// How long to wait before trying again after a failure.
   pub retry:     Duration,
   /// How often to show the same activity again while nothing changes, which
   /// also finds out that Discord closed the connection.
   pub idle:      Duration,
}

/// What should be on screen: the account it is for, and the activity's JSON.
pub type Shown = (Option<u64>, String);

pub enum Command {
   /// Show this, or take down what is shown.
   Show(Option<Shown>),
   Stop,
}

#[derive(Default)]
pub struct Status {
   pub connected:  bool,
   pub shown:      bool,
   pub last_error: Option<String>,
}

pub struct Worker {
   commands: Sender<Command>,
   status:   Arc<Mutex<Status>>,
   thread:   Option<JoinHandle<()>>,
}

impl Worker {
   #[must_use]
   pub fn start(config: Config) -> Self {
      let (commands, inbox) = mpsc::channel();
      let status = Arc::new(Mutex::new(Status::default()));
      let shared = Arc::clone(&status);
      let thread = thread::Builder::new()
         .name("steam-presence".to_owned())
         .spawn(move || run(&config, &inbox, &shared))
         .ok();
      Self {
         commands,
         status,
         thread,
      }
   }

   pub fn show(&self, shown: Option<Shown>) {
      // The worker is gone only after `stop`; nothing is left to tell.
      let _ = self.commands.send(Command::Show(shown));
   }

   /// What the worker last did, as JSON.
   #[must_use]
   pub fn status_json(&self) -> String {
      let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
      let error = status
         .last_error
         .as_deref()
         .map_or_else(|| "null".to_owned(), crate::steam::json_string);
      format!(
         "{{\"connected\":{},\"shown\":{},\"last_error\":{error}}}",
         status.connected, status.shown
      )
   }

   /// Takes down what is shown, closes the connection and ends the thread.
   pub fn stop(mut self) {
      let _ = self.commands.send(Command::Stop);
      if let Some(thread) = self.thread.take() {
         let _ = thread.join();
      }
   }
}

/// Applies a command; true when the worker should end.
fn apply(command: Command, desired: &mut Option<Shown>) -> bool {
   match command {
      Command::Show(shown) => {
         *desired = shown;
         false
      },
      Command::Stop => true,
   }
}

fn run(config: &Config, inbox: &Receiver<Command>, status: &Mutex<Status>) {
   let mut desired: Option<Shown> = None;
   let mut published: Option<Shown> = None;
   let mut connection: Option<Connection> = None;
   let update =
      |connection: &Option<Connection>, published: &Option<Shown>, error: Option<String>| {
         let mut status = status.lock().unwrap_or_else(PoisonError::into_inner);
         status.connected = connection.is_some();
         status.shown = published.is_some();
         if error.is_some() {
            status.last_error = error;
         }
      };
   'work: loop {
      let wait = if desired == published {
         config.idle
      } else {
         config.retry
      };
      match inbox.recv_timeout(wait) {
         Ok(command) => {
            if apply(command, &mut desired) {
               break 'work;
            }
            while let Ok(next) = inbox.try_recv() {
               if apply(next, &mut desired) {
                  break 'work;
               }
            }
         },
         Err(RecvTimeoutError::Timeout) => {
            // Idle. Discord may have closed the socket meanwhile, which takes
            // the activity down with it, and nothing says so. Showing the same
            // activity again changes nothing when the socket is fine and finds
            // out when it is not: the send fails, and the next pass reconnects.
            if desired.is_some() && desired == published {
               published = None;
            }
         },
         Err(RecvTimeoutError::Disconnected) => break 'work,
      }
      if desired == published {
         continue;
      }
      let error = publish(config, &mut connection, &mut published, &desired);
      update(&connection, &published, error);
   }
   // Closing the socket takes the activity down; asking first is only tidier.
   if published.is_some()
      && let Some(open) = connection.as_mut()
   {
      let _ = open.set_activity(process::id(), None);
   }
   published = None;
   connection = None;
   update(&connection, &published, None);
}

/// Brings Discord to `desired`. Returns the error that stopped it, if any.
fn publish(
   config: &Config,
   connection: &mut Option<Connection>,
   published: &mut Option<Shown>,
   desired: &Option<Shown>,
) -> Option<String> {
   let Some((user, activity)) = desired else {
      // Taking it down. With no connection there is nothing to take down:
      // Discord dropped the activity with the socket.
      let result = connection
         .as_mut()
         .map_or(Ok(()), |open| open.set_activity(process::id(), None));
      *published = None;
      return result.err().inspect(|_| *connection = None);
   };
   // Another account than the one the open socket belongs to: leave that one,
   // which takes the activity down there, and connect to the right one.
   let wrong = connection
      .as_ref()
      .is_some_and(|open| user.is_some() && open.user != *user);
   if wrong {
      *connection = None;
      *published = None;
   }
   if connection.is_none() {
      match Connection::connect(&config.client_id, &config.dirs, *user) {
         Ok(opened) => *connection = Some(opened),
         Err(why) => return Some(why),
      }
   }
   let open = connection.as_mut()?;
   match open.set_activity(process::id(), Some(activity)) {
      Ok(()) => {
         *published = desired.clone();
         None
      },
      Err(why) => {
         *connection = None;
         Some(why)
      },
   }
}
