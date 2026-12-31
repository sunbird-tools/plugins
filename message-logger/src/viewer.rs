//! The message log, a dialog listing deleted and edited messages newest first.
//!
//! Each label and each message text is drawn as a node of its own, so markdown
//! in a message cannot reach the lines around it.

use sunbird::plugin::ui::{
   Button,
   ButtonStyle,
   Scroll,
   Text,
   TextStyle,
};

use super::*;

/// Messages added to the log at a time.
const SHOWN: usize = 25;

/// The most rows read at once while looking for ones to show.
const MOST_READ: usize = 200;

/// Where a page of the log starts: the `(at, id)` of the row before it.
type Key = (u64, u64);

/// The open dialog.
struct Viewer {
   /// Closes the dialog when dropped.
   _dialog: Mounted,
   /// The scrolled items.
   list:    Node,
   /// The "Load more" button, and where it reads from, while older messages are
   /// left.
   more:    Option<(Node, Key)>,
   /// A "Load more" is being read, so another press is ignored.
   loading: bool,
}

thread_local! {
   /// The open log, if any.
   static VIEWER: RefCell<Option<Viewer>> = const { RefCell::new(None) };
   /// Counts closes, so a read can tell that its dialog is no longer wanted.
   static CLOSES: Flag<u64> = const { Flag::new(0) };
}

/// Closes the log, and drops whatever is still being read for it.
pub(super) fn close() {
   CLOSES.set(CLOSES.get().wrapping_add(1));
   VIEWER.take();
}

/// Whether an item for `entry` would hold only its labels, as for a delete of a
/// message this client never had.
fn bare(entry: &Entry) -> bool {
   entry.message.is_none()
      && entry.content.trim().is_empty()
      && entry.attachments.is_empty()
      && entry.changes.is_empty()
}

/// Up to [`SHOWN`] entries to show from `before` on, and where the next page
/// starts if any are left. Unreadable, ignored and bare entries are passed
/// over. Stops early, with a result nothing uses, once the dialog is closed.
async fn load(mut before: Option<Key>) -> Result<(Vec<Entry>, Option<Key>), String> {
   let closes = CLOSES.get();
   let mut found = Vec::new();
   // One more than is shown, to know whether anything is left.
   let mut size = SHOWN + 1;
   loop {
      let rows = history::page(before, size).await?;
      if rows.is_empty() || CLOSES.get() != closes {
         return Ok((found, None));
      }
      let options = Options::load();
      let account = STATE.with_borrow(|state| state.account);
      let held = found.len();
      for (at, id, entry) in rows {
         if let Some(entry) = entry
            && has_history(&entry)
            && !bare(&entry)
            && !excluded_entry(&options, &entry, account)
         {
            if found.len() == SHOWN {
               return Ok((found, before));
            }
            found.push(entry);
         }
         before = Some((at, id));
      }
      // A long run of hidden rows is crossed in fewer reads.
      if found.len() == held {
         size = (size * 2).min(MOST_READ);
      }
   }
}

/// Reads a page for the dialog. `None` if it was closed or replaced meanwhile,
/// an account switch included, or the read failed, which is reported.
async fn read_page(before: Option<Key>) -> Option<(Vec<Entry>, Option<Key>)> {
   let closes = CLOSES.get();
   let loaded = load(before).await;
   // A switch nothing has drawn yet closes the dialog here.
   read_account();
   if CLOSES.get() != closes {
      return None;
   }
   loaded
      .inspect_err(|err| {
         write(Level::Warn, &format!("reading the message log: {err}"));
         toast("Could not load message history");
      })
      .ok()
}

/// Opens the log on its newest page.
pub(super) async fn open() {
   read_account();
   close();
   let Some((entries, next)) = read_page(None).await else {
      return;
   };
   match show(&entries, next) {
      Ok(viewer) => VIEWER.set(Some(viewer)),
      Err(err) => draw_failed(&err),
   }
}

/// Answers a press whose items could not be drawn.
fn draw_failed(err: &UiError) {
   write(Level::Warn, &format!("message log: {err:?}"));
   toast("Could not load message history");
}

/// Adds the next page to the open log.
pub(super) async fn more() {
   let before = VIEWER.with_borrow_mut(|viewer| {
      let viewer = viewer.as_mut().filter(|viewer| !viewer.loading)?;
      let before = viewer.more.as_ref()?.1;
      viewer.loading = true;
      Some(before)
   });
   let Some(before) = before else {
      return;
   };
   let closes = CLOSES.get();
   let page = read_page(Some(before)).await;
   // The dialog open now, if any, is not the one this call was for.
   if CLOSES.get() != closes {
      return;
   }
   VIEWER.with_borrow_mut(|viewer| {
      let Some(viewer) = viewer else {
         return;
      };
      viewer.loading = false;
      let Some((entries, next)) = page else {
         return;
      };
      // On failure the button stays, to read the same page again.
      let items = match items(&entries) {
         Ok(items) => items,
         Err(err) => return draw_failed(&err),
      };
      let Some((button, _)) = viewer.more.take() else {
         return;
      };
      viewer.list.remove(&button);
      for item in items {
         viewer.list.insert(&item, None);
      }
      viewer.more = next.map(|next| {
         viewer.list.insert(&button, None);
         (button, next)
      });
   });
}

/// Opens the dialog on its first page.
fn show(entries: &[Entry], next: Option<Key>) -> Result<Viewer, UiError> {
   let list = Node::create(
      Hook::Logs.into(),
      &Component::Scroll(Scroll {
         max_height: Some(560),
         columns:    1,
      }),
   )?;
   if entries.is_empty() {
      list.insert(
         &line("No deleted or edited messages yet", TextStyle::Muted)?,
         None,
      );
   }
   for item in items(entries)? {
      list.insert(&item, None);
   }
   let more = match next {
      Some(next) => {
         let button = Node::create(
            Hook::LogsMore.into(),
            &Component::Button(Button {
               label:    "Load more".to_owned(),
               icon:     None,
               style:    ButtonStyle::Secondary,
               active:   false,
               disabled: false,
            }),
         )?;
         list.insert(&button, None);
         Some((button, next))
      },
      None => None,
   };
   let dialog = open_dialog(
      &Dialog {
         title:    "Message Logs".to_owned(),
         subtitle: None,
         size:     DialogSize::Large,
      },
      &list,
      None,
   )?;
   Ok(Viewer {
      _dialog: dialog,
      list,
      more,
      loading: false,
   })
}

/// An item for each entry. All are built before any is shown, so a failure
/// leaves the list as it was.
fn items(entries: &[Entry]) -> Result<Vec<Node>, UiError> {
   entries.iter().map(item).collect()
}

/// The name the message's saved copy gives its author.
fn author_name(entry: &Entry) -> Option<String> {
   let author = sunbird::plugin::json::Value::parse(entry.message.as_deref()?)?.get("author")?;
   ["global_name", "username"].iter().find_map(|key| {
      author
         .get(key)
         .and_then(|name| name.text())
         .filter(|name| !name.is_empty())
   })
}

/// Who and where, what happened and when, the text, and what it was before.
fn item(entry: &Entry) -> Result<Node, UiError> {
   let item = Node::create(
      Hook::Logs.into(),
      &Component::Column(Stack {
         gap:   Space::Xs,
         align: Align::Stretch,
         wrap:  false,
      }),
   )?;
   let add = |node: Node| item.insert(&node, None);

   let name = author_name(entry).map_or_else(|| "Unknown user".to_owned(), |name| escape(&name));
   let mut heading = format!("**{name}**");
   if let Some(channel) = entry.channel {
      heading.push_str(&format!(" in <#{channel}>"));
   }
   add(message_text(&heading, entry.guild)?);

   let mut status = Vec::new();
   if entry.deleted_at.is_some() {
      status.push(if entry.silent_at.is_some() {
         "Silently deleted".to_owned()
      } else {
         "Deleted".to_owned()
      });
   }
   if entry.changes.iter().any(|change| !change.removed) {
      status.push("Edited".to_owned());
   }
   status.push(when(last_at(entry)));
   add(line(&status.join(" · "), TextStyle::Muted)?);

   if !entry.content.trim().is_empty() {
      add(message_text(&entry.content, entry.guild)?);
   }
   if !entry.attachments.is_empty() {
      let files = entry
         .attachments
         .iter()
         .map(|file| file.filename.as_str())
         .collect::<Vec<_>>();
      add(line(
         &format!("Attachments: {}", files.join(", ")),
         TextStyle::Muted,
      )?);
   }
   for change in &entry.changes {
      let at = when(change.at);
      if change.removed {
         let removed = format!("Removed attachment {} · {at}", change.text);
         add(line(&removed, TextStyle::Muted)?);
         continue;
      }
      add(line(
         &format!("Earlier version · replaced {at}"),
         TextStyle::Muted,
      )?);
      add(if change.text.trim().is_empty() {
         line("(empty)", TextStyle::Body)?
      } else {
         message_text(&change.text, entry.guild)?
      });
   }
   add(Node::create(Hook::Logs.into(), &Component::Divider)?);
   Ok(item)
}

/// A node of plain text.
fn line(value: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(
      Hook::Logs.into(),
      &Component::Text(Text {
         value: value.to_owned(),
         style,
         color: None,
      }),
   )
}

/// `text` as Discord draws a message, or as plain text where the client has no
/// markup.
fn message_text(text: &str, guild: Option<u64>) -> Result<Node, UiError> {
   Node::create_markup(Hook::Logs.into(), text).or_else(|_| {
      let plain = NAMES.with_borrow(|names| markup::plain(text, &InGuild { names, guild }, now()));
      line(&plain, TextStyle::Body)
   })
}
