//! The database of deleted and edited messages, which keeps more than the
//! bounded set held in memory.
//!
//! One table, keyed by account and message ID, holds each entry as JSON. After
//! [`init`] every write goes through one queue that [`flush`] runs, so writes
//! keep their order, a failed one can be retried, and an export or archive sees
//! all changes made before it. A caller with a change only marks it.

use std::iter;

use sunbird::plugin::{
   database::{
      self,
      Statement,
      Value,
   },
   json,
};

use super::*;

/// `at` is [`last_at`], what rows expire by. IDs are text from [`key`].
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS history (
   account TEXT NOT NULL, id TEXT NOT NULL, channel TEXT, at INTEGER NOT NULL,
   deleted INTEGER NOT NULL, entry TEXT NOT NULL, PRIMARY KEY(account,id)
) WITHOUT ROWID";

/// Wait before trying a failed write again.
const RETRY_MS: u32 = 10_000;

/// Deletes rows older than `?1`, whether by age or once archived, but stops at
/// the `?2`th oldest row. One statement for all of a large history would pass
/// the host's time limit every time it was tried.
const EXPIRE: &str = "DELETE FROM history WHERE at < min(?1, coalesce((SELECT at+1 FROM history \
                      ORDER BY at LIMIT 1 OFFSET ?2), ?1))";

/// How many rows [`expire`] first tries to delete at once.
const BATCH: u64 = 5000;

/// The batch below which [`expire`] gives up instead of halving again.
const SMALLEST_BATCH: u64 = 100;

/// A SQLite integer, clamped to what one holds.
pub(super) fn number(n: u64) -> Value {
   Value::Integer(i64::try_from(n).unwrap_or(i64::MAX))
}

/// An ID as the table stores it. Fixed width, so ranges sort by unsigned
/// snowflake even above `i64::MAX`.
fn key(id: u64) -> Value {
   Value::Text(format!("{id:020}"))
}

/// A statement for the queue.
fn statement(sql: &str, args: Vec<Value>) -> Statement {
   Statement {
      sql: sql.to_owned(),
      args,
   }
}

/// Writes one entry. `keep_saved` leaves an existing row as it is.
fn put(account: u64, id: u64, entry: &Entry, keep_saved: bool) -> Statement {
   let conflict = if keep_saved { "IGNORE" } else { "REPLACE" };
   statement(
      &format!(
         "INSERT OR {conflict} INTO history(account,id,channel,at,deleted,entry) \
          VALUES(?,?,?,?,?,?)"
      ),
      vec![
         key(account),
         key(id),
         entry.channel.map_or(Value::Null, key),
         number(last_at(entry)),
         Value::Integer(i64::from(entry.deleted_at.is_some())),
         Value::Text(entry.to_json()),
      ],
   )
}

/// The storage keys where earlier versions kept history, with their accounts.
fn legacy_keys() -> impl Iterator<Item = (String, u64)> {
   storage::keys().into_iter().filter_map(|name| {
      let account = name.strip_prefix(SAVED)?.parse().ok()?;
      Some((name, account))
   })
}

/// Imports one account's history from storage into the database, then removes
/// it from storage. Nothing is removed unless every message reads completely.
async fn migrate(name: &str, account: u64) -> Result<(), String> {
   let text = storage::get(name).ok_or("could not read saved history")?;
   let list = json::Value::parse(&text)
      .filter(|v| v.kind() == json::Kind::Array)
      .ok_or("invalid saved history")?;
   let mut writes = Vec::new();
   for row in list.items() {
      let id = row
         .get("id")
         .and_then(|v| v.unsigned())
         .ok_or("invalid saved message id")?;
      let changes = row
         .get("changes")
         .filter(|v| v.kind() == json::Kind::Array)
         .ok_or("invalid saved edits")?
         .items()
         .len();
      let attachments = row
         .get("attachments")
         .filter(|v| v.kind() == json::Kind::Array)
         .ok_or("invalid saved attachments")?
         .items()
         .len();
      let entry = Entry::from_json(row).ok_or("invalid saved message")?;
      if entry.changes.len() != changes
         || entry.attachments.len() != attachments
         || !has_history(&entry)
      {
         return Err("incomplete saved history".into());
      }
      writes.push(put(account, id, &entry, true));
   }
   // A restart between commit and the JSON writer finishing can repeat this
   // import.
   database::transaction(writes).await?;
   storage::delete(name);
   Ok(())
}

/// Creates the table. With saving on, imports old history and queues ageing out
/// what is past the days to keep; with it off, erases whatever is saved.
pub(super) async fn init(options: &Options) -> Result<(), String> {
   database::transaction(vec![
      statement(SCHEMA, vec![]),
      statement(
         "CREATE INDEX IF NOT EXISTS history_age ON history(at)",
         vec![],
      ),
      statement(
         "CREATE INDEX IF NOT EXISTS history_chat ON history(account,channel,deleted,id)",
         vec![],
      ),
   ])
   .await?;
   ENABLED.set(options.keep_across_restarts);
   if options.keep_across_restarts {
      for (name, account) in legacy_keys() {
         if let Err(err) = migrate(&name, account).await {
            write(
               Level::Warn,
               &format!("History import failed, original retained: {err}"),
            );
            if options.toast_import_failed {
               toast("Some saved history could not be imported. The original was kept.");
            }
         }
      }
      prune();
   } else {
      database::execute("DELETE FROM history".into(), vec![]).await?;
      for (name, _) in legacy_keys() {
         storage::delete(&name);
      }
   }
   Ok(())
}

/// The write queue: what [`drain`] has left to do.
#[derive(Default)]
struct Pending {
   /// Messages whose saved row is wanted. A read asked for by several
   /// decorations runs once.
   reads:      HashSet<u64>,
   /// Messages whose entry changed, to be written or deleted by [`collect`].
   dirty:      HashSet<u64>,
   /// Statements ready to run, in order.
   commands:   Vec<Statement>,
   /// Whether a writer is scheduled or at work.
   running:    bool,
   /// Raised when rows are erased or the account switches, so a read begun
   /// earlier is discarded.
   generation: u64,
   /// History past the days to keep is to be archived or deleted. Which of
   /// the two is settled when it runs, as the settings may change meanwhile.
   aged:       bool,
   /// Rows older than this are in an archive and still to be deleted.
   /// [`drain`] does that before anything else: a row written back with an old
   /// time between two batches would be deleted with text no archive has.
   archived:   Option<u64>,
   /// An export was asked for.
   export:     bool,
   /// No rotation before this time (ms), set when one fails.
   retry_at:   u64,
}

thread_local! {
   /// When "Days to keep" or "Archive instead of deleting" last changed.
   static AGE_SET: Flag<Option<u64>> = const { Flag::new(None) };
   /// "Keep history across restarts", as last applied.
   static ENABLED: Flag<bool> = const { Flag::new(false) };
   /// The write queue.
   static PENDING: RefCell<Pending> = RefCell::new(Pending::default());
}

/// Changes the queue and schedules the writer if none is running.
fn queue(change: impl FnOnce(&mut Pending)) {
   PENDING.with_borrow_mut(|pending| {
      change(pending);
      if !pending.running {
         pending.running = true;
         defer(Hook::Persist.into(), 0);
      }
   });
}

/// Message `id`'s entry changed and is to be saved.
pub(super) fn changed(id: u64) {
   if ENABLED.get() {
      queue(|pending| {
         pending.dirty.insert(id);
      });
   }
}

/// Asks for message `id`'s saved row, unless already merged into memory.
pub(super) fn request(id: u64) {
   if ENABLED.get() && STATE.with_borrow(|s| s.account.is_some() && !s.checked.contains(&id)) {
      queue(|pending| {
         pending.reads.insert(id);
      });
   }
}

/// Turns dirty ids into writes. A row may only be replaced or deleted once its
/// saved form has been merged into memory (`checked`), or older versions would
/// be lost. An unchecked id stays dirty for `drain` to read first. When
/// `leaving` the account there is no later read, so history in memory is
/// inserted only if no row exists, and nothing is deleted: a saved row wins
/// over what memory has.
fn collect(pending: &mut Pending, leaving: bool) {
   if pending.dirty.is_empty() {
      return;
   }
   let options = Options::load();
   STATE.with_borrow(|state| {
      let Some(account) = state.account else { return };
      pending.dirty.retain(|&id| {
         let checked = state.checked.contains(&id);
         if !checked && !leaving {
            return true;
         }
         let kept = state
            .seen
            .get(&id)
            .filter(|entry| has_history(entry) && !excluded_entry(&options, entry, state.account));
         if let Some(entry) = kept {
            pending.commands.push(put(account, id, entry, !checked));
         } else if checked {
            pending.commands.push(statement(
               "DELETE FROM history WHERE account=? AND id=?",
               vec![key(account), key(id)],
            ));
         }
         false
      });
   });
}

/// Queues the leaving account's unsaved history and drops reads meant for it.
/// Call before its state is thrown away.
pub(super) fn switch_account() {
   PENDING.with_borrow_mut(|pending| {
      collect(pending, true);
      pending.reads.clear();
      pending.generation += 1;
   });
}

/// Erases every account's saved history, and anything queued for it.
pub(super) fn clear() {
   queue(|pending| {
      pending.generation += 1;
      pending.dirty.clear();
      pending.reads.clear();
      pending.commands.clear();
      // The erase takes those rows too, and must not wait for them.
      pending.archived = None;
      pending
         .commands
         .push(statement("DELETE FROM history", vec![]));
   });
   for (name, _) in legacy_keys() {
      storage::delete(&name);
   }
}

/// Erases the signed-in account's rows for one channel.
pub(super) fn clear_chat(channel: u64) {
   if ENABLED.get()
      && let Some(account) = STATE.with_borrow(|s| s.account)
   {
      queue(|pending| {
         pending.generation += 1;
         collect(pending, false);
         pending.commands.push(statement(
            "DELETE FROM history WHERE account=? AND channel=?",
            vec![key(account), key(channel)],
         ));
      });
   }
}

/// Applies the "Keep history across restarts" switch: on saves what memory
/// holds, off erases.
pub(super) fn enabled(on: bool) {
   ENABLED.set(on);
   if on {
      queue(|pending| {
         STATE.with_borrow(|s| {
            pending.dirty.extend(
               s.seen
                  .iter()
                  .filter(|(_, e)| has_history(e))
                  .map(|(&id, _)| id),
            )
         });
      });
   } else {
      clear();
   }
}

/// Rows older than a given `(at, id)`, newest first. `+account` has the
/// walk follow the age index instead of sorting all of an account's entries.
const OLDER: &str = "SELECT at,id,entry FROM history WHERE +account=? AND (at,id) < (?,?)
   ORDER BY at DESC, id DESC LIMIT ?";

/// Up to `limit` of the signed-in account's messages with history that are
/// older than `before`, an `(at, id)` key, as `(at, id, entry)` newest first.
/// While history is not saved this is what is in memory. A saved entry that
/// does not parse is `None`. Empty once nothing older is left.
///
/// Fails if history is cleared or the account switched during the read.
pub(super) async fn page(
   before: Option<(u64, u64)>,
   limit: usize,
) -> Result<Vec<(u64, u64, Option<Entry>)>, String> {
   let before = before.unwrap_or((u64::MAX, u64::MAX));
   if !ENABLED.get() {
      return Ok(STATE.with_borrow(|state| {
         let mut found = state
            .seen
            .iter()
            .filter(|(_, entry)| has_history(entry))
            .map(|(&id, entry)| (last_at(entry), id, entry))
            .filter(|&(at, id, _)| (at, id) < before)
            .collect::<Vec<_>>();
         found.sort_unstable_by_key(|&(at, id, _)| std::cmp::Reverse((at, id)));
         found
            .into_iter()
            .take(limit)
            .map(|(at, id, entry)| (at, id, Some(entry.clone())))
            .collect()
      }));
   }
   let Some(account) = STATE.with_borrow(|s| s.account) else {
      return Ok(Vec::new());
   };
   let generation = PENDING.with_borrow(|p| p.generation);
   let mut limit = u64::try_from(limit).unwrap_or(u64::MAX);
   // Large entries can pass the host's limit on one result.
   let found = loop {
      let args = vec![key(account), number(before.0), key(before.1), number(limit)];
      match database::query(OLDER.into(), args).await {
         Err(_) if limit > 1 => limit /= 2,
         other => break other?,
      }
   };
   if PENDING.with_borrow(|p| p.generation != generation)
      || STATE.with_borrow(|s| s.account != Some(account))
   {
      return Err("history changed while it was read".into());
   }
   found
      .rows
      .iter()
      .map(|row| {
         let [Value::Integer(at), Value::Text(id), entry] = row.as_slice() else {
            return Err("unreadable history row".to_owned());
         };
         let id = id.parse().map_err(|_| "unreadable history row")?;
         let entry = match entry {
            Value::Text(text) => Entry::parse(text).map(|entry| usable(id, entry)),
            _ => None,
         };
         Ok((u64::try_from(*at).unwrap_or(0), id, entry))
      })
      .collect()
}

/// Notes a change to how old history may get, so that nothing is aged out by a
/// value still being typed. The next start or hourly check applies it.
pub(super) fn age_setting_changed() {
   AGE_SET.set(Some(now()));
}

/// Queues dealing with history past the days to keep.
pub(super) fn prune() {
   if ENABLED.get() {
      queue(|pending| pending.aged = true);
   }
}

/// Queues an export of everything saved.
pub(super) fn export() {
   queue(|pending| pending.export = true);
}

/// A saved row made ready to use. `bot` comes from the snapshot where the row
/// has none, and a snapshot that is not of this message and author is dropped.
fn usable(id: u64, mut row: Entry) -> Entry {
   let snapshot = row.message.as_deref().and_then(json::Value::parse);
   row.bot = row
      .bot
      .or_else(|| snapshot.as_ref()?.get("author")?.get("bot")?.boolean());
   row.message = row.message.filter(|_| {
      snapshot.is_some_and(|value| {
         value.get("id").and_then(|id| id.unsigned()) == Some(id)
            && value
               .get("timestamp")
               .and_then(|value| value.text())
               .is_some()
            && value
               .get("author")
               .and_then(|author| author.get("id"))
               .and_then(|id| id.unsigned())
               == row.author
            && row.author.is_some()
      })
   });
   row
}

/// Merges a saved row into memory, where the newer parts win, and marks it
/// checked. Returns false if it has an undated change, is ignored or is already
/// merged.
fn restore(id: u64, mut row: Entry, options: &Options) -> bool {
   if row.changes.iter().any(|c| c.at == 0) {
      return false;
   }
   row = usable(id, row);
   STATE.with_borrow_mut(|state| {
      if state.checked.contains(&id) || excluded_entry(options, &row, state.account) {
         return false;
      }
      let entry = state.slot(id);
      if entry.message.is_some() {
         if entry.changes.is_empty() && entry.content != row.content && row.deleted_at.is_none() {
            if options.keep_edits {
               row.changes.push(Change {
                  text:    std::mem::take(&mut row.content),
                  removed: false,
                  at:      now(),
               });
            }
            // Saved even without a new version, to keep the row's text current.
            changed(id);
         }
         row.content = std::mem::take(&mut entry.content);
         row.attachments = std::mem::take(&mut entry.attachments);
         row.message = entry.message.take();
      }
      row.changes.append(&mut entry.changes);
      if row.changes.len() > CHANGES_LIMIT {
         row.changes.drain(..row.changes.len() - CHANGES_LIMIT);
      }
      row.deleted_at = entry.deleted_at.or(row.deleted_at);
      row.silent_at = entry.silent_at.or(row.silent_at);
      *entry = row;
      state.checked.insert(id);
      true
   })
}

/// Runs a query for `id, entry` rows and [`restore`]s them, unless the table or
/// account changed meanwhile.
async fn read(account: u64, sql: String, args: Vec<Value>) -> Result<(), String> {
   let generation = PENDING.with_borrow(|p| p.generation);
   let found = database::query(sql, args).await?;
   if !ENABLED.get()
      || PENDING.with_borrow(|p| p.generation != generation)
      || STATE.with_borrow(|s| s.account != Some(account))
   {
      return Ok(());
   }
   let options = Options::load();
   let mut changed = false;
   for cells in found.rows {
      if let [Value::Text(id), Value::Text(text)] = cells.as_slice()
         && let Ok(id) = id.parse()
         && let Some(row) = Entry::parse(text)
      {
         changed |= restore(id, row, &options);
      }
   }
   if changed {
      redraw(None);
   }
   Ok(())
}

/// Loads message `id`'s saved row now, for a dialog that needs it.
pub(super) async fn load_one(id: u64) {
   if ENABLED.get()
      && let Some(account) = STATE.with_borrow(|s| s.account.filter(|_| !s.checked.contains(&id)))
   {
      let sql = "SELECT id,entry FROM history WHERE account=? AND id=?";
      if let Err(err) = read(account, sql.into(), vec![key(account), key(id)]).await {
         write(Level::Warn, &format!("loading edits: {err}"));
      }
   }
}

/// Loads up to 100 saved deleted messages of `channel` with IDs between `low`
/// and `high`, both excluded.
pub(super) async fn deleted(channel: u64, low: Option<u64>, high: Option<u64>) {
   if ENABLED.get()
      && let Some(account) = STATE.with_borrow(|s| s.account)
   {
      let sql = "SELECT id,entry FROM history WHERE account=? AND channel=? AND deleted=1
                 AND id>? AND id<? ORDER BY id DESC LIMIT 100";
      if let Err(err) = read(account, sql.into(), vec![
         key(account),
         key(channel),
         key(low.unwrap_or(0)),
         key(high.unwrap_or(u64::MAX)),
      ])
      .await
      {
         write(Level::Warn, &format!("loading deleted messages: {err}"));
      }
   }
}

/// Runs one statement.
async fn write_one(statement: &Statement) -> Result<(), String> {
   database::execute(statement.sql.clone(), statement.args.clone())
      .await
      .map(drop)
}

/// Whether the database would refuse this statement however often it is tried.
/// Only an oversized value is known to be like that. Anything else, such as a
/// lock, a full disk or the host's time limit, is assumed to pass, because
/// dropping a write that could have succeeded loses history or skips an erase.
fn refused(error: &str) -> bool {
   error.contains("too big")
}

/// Writes `batch` in order. A statement that can never succeed is dropped, so
/// it cannot hold up later ones. On any other failure the unwritten statements
/// go back in front of anything queued meanwhile, so a later erase still runs
/// after them, and this returns `Err`.
async fn commit(batch: Vec<Statement>) -> Result<(), String> {
   if database::transaction(batch.clone()).await.is_ok() {
      return Ok(());
   }
   let mut rest = batch.into_iter();
   let mut dropped = 0;
   let mut result = Ok(());
   while let Some(next) = rest.next() {
      let Err(err) = write_one(&next).await else {
         continue;
      };
      if refused(&err) {
         dropped += 1;
         continue;
      }
      PENDING.with_borrow_mut(|p| {
         p.commands.splice(..0, iter::once(next).chain(rest));
      });
      result = Err(err);
      break;
   }
   if dropped > 0 {
      write(
         Level::Warn,
         &format!("message history: the database refused {dropped} writes"),
      );
   }
   result
}

/// Writes all saved history out and says how that went. A press is always
/// answered, whatever the toast switches say.
async fn export_saved() {
   match archive::write(None).await {
      Ok(Some((folder, rows))) => {
         let noun = if rows == 1 { "message" } else { "messages" };
         toast(&format!("Exported {rows} {noun}"));
         if let Err(err) = folder.show().await {
            write(Level::Warn, &format!("showing the export: {err:?}"));
         }
      },
      Ok(None) => toast("No saved message history to export"),
      Err(err) => {
         write(Level::Warn, &format!("exporting message history: {err}"));
         toast("Could not export message history");
      },
   }
}

/// The time before which every row is to be archived, if a rotation is due.
async fn rotation_due(options: &Options) -> Result<Option<u64>, String> {
   let found = database::query("SELECT MIN(at) FROM history".into(), vec![]).await?;
   let oldest = match found.rows.first().map(Vec::as_slice) {
      Some([Value::Integer(at)]) => u64::try_from(*at).ok(),
      _ => None,
   };
   Ok(dates::rotation(
      now(),
      whole_days(options.days_to_keep),
      oldest,
   ))
}

/// Deletes the rows older than `before`, a batch at a time, for as long as
/// `wanted` says so. A batch that fails is tried again at half the size.
async fn expire(before: u64, wanted: impl Fn() -> bool) -> Result<(), String> {
   let mut batch = BATCH;
   while wanted() {
      match database::execute(EXPIRE.into(), vec![number(before), number(batch)]).await {
         Ok(0) => break,
         Ok(_) => {},
         Err(err) => {
            batch /= 2;
            if batch < SMALLEST_BATCH {
               return Err(err);
            }
         },
      }
   }
   Ok(())
}

/// Archives old history and leaves what was archived for [`drain`] to delete. A
/// failed archive deletes nothing and waits a day, since every try can leave a
/// folder behind.
async fn rotate_old(options: &Options) {
   if now() < PENDING.with_borrow(|p| p.retry_at) {
      return;
   }
   let before = match rotation_due(options).await {
      Ok(Some(before)) => before,
      Ok(None) => return,
      // Nothing was tried, so the next check need not wait.
      Err(err) => {
         write(
            Level::Warn,
            &format!("checking for history to archive: {err}"),
         );
         return;
      },
   };
   match archive::write(Some(before)).await {
      Ok(Some(_)) => PENDING.with_borrow_mut(|p| p.archived = Some(before)),
      Ok(None) => {},
      Err(err) => {
         PENDING.with_borrow_mut(|p| p.retry_at = now() + DAY);
         write(Level::Warn, &format!("archiving message history: {err}"));
         if options.toast_save_failed {
            toast("Could not archive old message history");
         }
      },
   }
}

/// Archives or deletes history past the days to keep, as the settings now say.
/// Nothing else expires rows by age. Does nothing shortly after either setting
/// changed. A failed delete stays asked for.
async fn age_out() -> Result<(), String> {
   let options = Options::load();
   if !ENABLED.get() || !dates::settled(now(), AGE_SET.get()) {
      return Ok(());
   }
   if archiving(&options) {
      rotate_old(&options).await;
      return Ok(());
   }
   let oldest = dates::cutoff(now(), whole_days(options.days_to_keep));
   // A change of setting partway, such as turning archiving on, stops it.
   expire(oldest, || dates::settled(now(), AGE_SET.get()))
      .await
      .inspect_err(|_| PENDING.with_borrow_mut(|p| p.aged = true))
}

/// Carries out everything queued: first the delete an archive left, then
/// writes, so that an export or an archive has every change made before it.
async fn drain() -> Result<(), String> {
   loop {
      if let Some(before) = PENDING.with_borrow(|p| p.archived) {
         expire(before, || true).await?;
         PENDING.with_borrow_mut(|p| p.archived = None);
         continue;
      }
      let batch = PENDING.with_borrow_mut(|p| std::mem::take(&mut p.commands));
      if !batch.is_empty() {
         commit(batch).await?;
         continue;
      }
      // Without an account nothing is read or collected, but the queued work
      // below still runs.
      if let Some(account) = STATE.with_borrow(|s| s.account) {
         let (generation, ids) = PENDING.with_borrow_mut(|p| {
            let ids = STATE.with_borrow(|s| {
               p.reads.retain(|id| !s.checked.contains(id));
               p.dirty
                  .union(&p.reads)
                  .filter(|id| !s.checked.contains(id))
                  .copied()
                  .take(16)
                  .collect::<Vec<_>>()
            });
            (p.generation, ids)
         });
         if !ids.is_empty() {
            let marks = vec!["?"; ids.len()].join(",");
            let sql = format!("SELECT id,entry FROM history WHERE account=? AND id IN ({marks})");
            let mut args = vec![key(account)];
            args.extend(ids.iter().copied().map(key));
            read(account, sql, args).await?;
            if PENDING.with_borrow(|p| generation == p.generation) {
               STATE.with_borrow_mut(|state| {
                  if state.checked.len() >= LIMIT {
                     state.checked.retain(|id| state.seen.contains_key(id));
                  }
                  state.checked.extend(ids);
               });
            }
            continue;
         }
         PENDING.with_borrow_mut(|p| collect(p, false));
         if PENDING.with_borrow(|p| !p.commands.is_empty()) {
            continue;
         }
      }
      // Exporting goes first, so it includes what a rotation is about to move.
      if PENDING.with_borrow_mut(|p| std::mem::take(&mut p.export)) {
         export_saved().await;
         continue;
      }
      if PENDING.with_borrow_mut(|p| std::mem::take(&mut p.aged)) {
         age_out().await?;
         continue;
      }
      break;
   }
   Ok(())
}

/// Runs the queue until it is empty, however long the database is unavailable.
/// `running` stays set meanwhile, so nothing starts a second writer.
pub(super) async fn flush() {
   let mut told = false;
   while let Err(err) = drain().await {
      // A press gets its answer now, not whenever the database comes back.
      if PENDING.with_borrow_mut(|p| std::mem::take(&mut p.export)) {
         toast("Could not export message history");
      }
      // Once an outage, not once a try.
      if !told {
         told = true;
         write(Level::Warn, &format!("message history: {err}"));
         if Options::load().toast_save_failed {
            toast("Could not update message history");
         }
      }
      sleep(RETRY_MS).await;
   }
   PENDING.with_borrow_mut(|p| p.running = false);
}
