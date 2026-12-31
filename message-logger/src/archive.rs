//! Writes saved history out to Sunbird's exports folder. Nothing here deletes.

use sunbird::plugin::{
   database::{
      self,
      Value,
   },
   files::{
      self,
      Folder,
   },
};

use super::{
   history::number,
   *,
};

/// Rows asked for at once, fewer while a read of that many fails.
const PAGE: u64 = 200;

/// One JSON line per row, after `(account, id)`. SQLite builds it, so a row
/// whose entry no longer parses is written too. `+at` keeps the age index from
/// replacing the walk in key order.
const LINES: &str = "SELECT account, id, json_object(
      'account', ltrim(account,'0'), 'id', ltrim(id,'0'), 'channel', ltrim(channel,'0'),
      'at', at, 'time', strftime('%Y-%m-%dT%H:%M:%SZ', at/1000, 'unixepoch'),
      'deleted', json(iif(deleted,'true','false')),
      'entry', iif(json_valid(entry), json(entry), entry))
   FROM history WHERE (account,id) > (?,?) AND (? IS NULL OR +at < ?)
   ORDER BY account, id LIMIT ?";

/// Whether old history is moved to files instead of deleted. Only desktop
/// clients have an export folder.
pub(super) fn archiving(options: &Options) -> bool {
   options.archive_old && desktop()
}

/// Writes the rows older than `before`, or all of them, to `history.jsonl` in a
/// new export folder. Returns the folder and the row count, or `None` when no
/// row matches, in which case no folder is made. `Ok` means every matching row
/// is in the file.
///
/// The caller must keep the table unwritten meanwhile.
pub(super) async fn write(before: Option<u64>) -> Result<Option<(Folder, u64)>, String> {
   let before = before.map_or(Value::Null, number);
   let counted = database::query(
      "SELECT COUNT(*) FROM history WHERE ? IS NULL OR at < ?".into(),
      vec![before.clone(), before.clone()],
   )
   .await?;
   let count = match counted.rows.first().map(Vec::as_slice) {
      Some([Value::Integer(n)]) => u64::try_from(*n).unwrap_or(0),
      _ => return Err("could not count saved history".into()),
   };
   if count == 0 {
      return Ok(None);
   }

   let mut after = (String::new(), String::new());
   let mut page = PAGE;
   let mut written = 0;
   let mut output = None;
   loop {
      let args = vec![
         Value::Text(after.0.clone()),
         Value::Text(after.1.clone()),
         before.clone(),
         before.clone(),
         number(page),
      ];
      let found = match database::query(LINES.into(), args).await {
         Ok(found) => found,
         Err(_) if page > 1 => {
            page /= 2;
            continue;
         },
         Err(err) => return Err(err),
      };
      if found.rows.is_empty() {
         break;
      }
      let mut chunk = String::new();
      for row in &found.rows {
         let [Value::Text(account), Value::Text(id), Value::Text(line)] = row.as_slice() else {
            return Err("unreadable history row".into());
         };
         chunk.push_str(line);
         chunk.push('\n');
         after = (account.clone(), id.clone());
         written += 1;
      }
      // Made only once there is something to put in it, since the plugin can
      // never remove it.
      let (_, file) = match &mut output {
         Some(output) => output,
         none => {
            let folder = files::new_folder().map_err(|err| format!("{err:?}"))?;
            let file = folder
               .create("history.jsonl")
               .map_err(|err| format!("{err:?}"))?;
            none.insert((folder, file))
         },
      };
      file
         .write(chunk.into_bytes())
         .await
         .map_err(|err| format!("{err:?}"))?;
      page = PAGE;
   }
   if written < count {
      return Err(format!("only {written} of {count} rows were read"));
   }
   Ok(output.map(|(folder, _)| (folder, written)))
}
