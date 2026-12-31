# message-logger

A [Sunbird](https://github.com/sunbird-tools/sunbird) plugin that keeps the messages Discord would
take away. Deleted messages stay in chat, marked, and edited messages keep their earlier versions.
You can browse them in a log, save them across restarts, export them and archive old ones.

## What it keeps

- Messages that others (or you) delete, including bulk deletes.
- Earlier versions of edited messages, at most 50 per message.
- Attachments an edit took off a message, as names and Discord links.
- Messages hidden by a "silent delete", where a new message reuses the old one's ID. The original
  stays, marked "Silently deleted".

It works from the messages your client receives. A message deleted before the plugin saw it is
looked up in Discord's own cache, and if it is not there its text is unknown.

In chat:

- Click Discord's "(edited)" mark for the edit history (desktop).
- A message's menu has "Toggle Deleted Highlight" and "Clear Message History".
- The toolbar over a hovered message has a "Clear history" button, which does the same as "Clear
  Message History" (desktop).
- A channel's or person's menu has "Clear Message Log". It appears only when the plugin has history
  from that chat loaded.

The plugin asks for the "Save files" permission (`files`), which exports and archives need.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Delete style | Red text | Red text, or a red overlay over the whole row |
| Keep deleted messages | On | Off lets new deletes through |
| Collapse deleted messages | Off | Folds deleted messages into one row. Desktop only |
| Keep edit history | On | Records and shows earlier versions. Off records nothing new and hides them in chat, but keeps what was recorded |
| Keep removed attachments | On | Leaves attachments an edit removed on the message. Off lets them go, without recording them |
| Show edits in chat | On | Draws earlier versions with the message. Off leaves them to the "(edited)" click and the log |
| Ignore bots | On | Skips messages from bots |
| Ignore my messages | Off | Skips edits and deletes of your own messages |
| Ignored users | Empty | User IDs, separated by commas or spaces |
| Ignored channels | Empty | Channel IDs, the same way |
| Ignored servers | Empty | Server IDs, the same way |
| Keep history across restarts | Off | Saves history on this device. Turning it off erases the saved history of every account |
| Block silent deletes | On | Keeps the original of a silently deleted message |
| Archive instead of deleting | Off | Once saved history reaches twice the days to keep, moves everything past those days into a file. Turning it off deletes that history instead. Needs history kept across restarts. Desktop only |
| Days to keep saved history | 30 | Saved history older than this is deleted or archived. 0 keeps it until you clear it. A change applies at the next start or hourly check |
| Notify about silent deletes | On | A notice when a silent delete is blocked |
| Notify when old history can't be imported | On | A notice when history from an earlier version of the plugin can't be imported |
| Notify when history can't be saved | On | A notice when changes to saved history, or an archive, can't be written |

"Export history" and "Open message logs" always report failures, whatever the notice switches say.
"Clear saved history" shows nothing, and if the database cannot be written the erase waits in
memory, with only the "can't be saved" notice.

The ignore settings also hide what was already kept. They do not filter exports and archives.

Below the settings are three buttons:

- **Open message logs**: deleted and edited messages, newest first, 25 at a time. It shows the
  signed-in account and follows the ignore settings. It reads the saved history, or what is in
  memory while saving is off, and leaves out deletes of messages whose content it never got.
- **Export history**: writes everything saved to a new folder and opens it. Desktop only.
- **Clear saved history**: see [Clearing](#clearing).

## Where your messages are

By default they are only in memory, and are gone when Discord quits or you switch accounts. Memory holds 8192 messages.
When it is full, the oldest eighth is dropped, messages without history first.

With "Keep history across restarts" on, messages that were deleted or edited are written to a
database. Other messages are never written. History saved by an earlier version of the plugin is
imported into it on start. With the switch off, anything saved is erased on start.

On Linux the database is

```
~/.local/share/discord-phoenix/sunbird/databases/dfd8d0fbf26f4787bb04b6a1f4a55f32e230ede87589bfdfa8ea54ccd3c11097.sqlite
```

with `-wal` and `-shm` files beside it. The name is the SHA-256 of `message-logger`. Sunbird picks
the location, and the plugin cannot change it.

## Archiving and export

"Days to keep" (call it N) applies to saved history, and is checked on start and hourly. Without
archiving, saved rows older than N days are deleted at the check, and can be seen until then.

With "Archive instead of deleting" on, nothing happens until the oldest saved entry is older than
2N days. Then everything older than N days is written to one file and deleted from the database.
With N at 30, the first archive happens when something passes 60 days, takes everything past 30, and
the next follows about 30 days later. If the archive fails, nothing is deleted, and it is tried
again a day later or after a restart.

A change to "Archive instead of deleting" or to "Days to keep" applies at the next start or hourly
check, never as you type. The hourly check waits for the one after if either changed in the last
five minutes. Turning archiving off means rows past N days are then deleted without being written
anywhere. With archiving on, lowering N only moves the two thresholds: rows past the new N are
archived, once the oldest is older than twice the new N.

Each archive or export is a new folder, on Linux

```
~/.local/share/discord-phoenix/sunbird/exports/message-logger-<timestamp>/history.jsonl
```

Exports need saved history. With saving off there is nothing to export.

### File format

One JSON object per line, for every account, ordered by account then message ID.

| Field | Value |
|---|---|
| `account` | ID of the signed-in account that saw the message, a string |
| `id` | Message ID, a string |
| `channel` | Channel ID, a string, or `null` |
| `at` | Latest delete or edit, in milliseconds since 1970 |
| `time` | The same as a UTC date and time |
| `deleted` | `true` if the message was deleted |
| `entry` | What was saved, below |

`entry` holds `content` (the last text), `attachments` (`id`, `filename`), `changes` (earlier
versions as `text`, `removed`, `at`, where `removed` means `text` names removed attachments),
`deleted_at`, `silent_at`, `channel`, `guild`, `author`, `bot` and `message` (Discord's message as a
JSON string, or `null`, which is where attachment links are). IDs inside `entry` are numbers too
large for JavaScript or `jq` to hold exactly, so read them with something that keeps 64-bit
integers. A row that no longer parses is still written, with `entry` as a string.

An invented example:

```json
{"account":"100000000000000001","id":"200000000000000002","channel":"300000000000000003","at":1767139200000,"time":"2025-12-31T00:00:00Z","deleted":true,"entry":{"content":"see you at nine","attachments":[],"changes":[{"text":"see you at eight","removed":false,"at":1767139100000}],"deleted_at":1767139200000,"silent_at":null,"channel":300000000000000003,"guild":null,"author":400000000000000004,"bot":false,"message":"{\"id\":\"200000000000000002\",\"content\":\"see you at nine\",\"timestamp\":\"2025-12-30T23:58:00+00:00\",\"author\":{\"id\":\"400000000000000004\",\"username\":\"example_user\"}}"}}
```

## Clearing

- **Clear Message History** (one message): forgets its earlier versions. A deleted message is
  removed from chat and from saved history.
- **Clear Message Log** (one chat): the same for the chat, and erases the signed-in account's saved
  rows for it.
- **Clear saved history**: forgets all history in memory and erases the saved history of every
  account.

None of these removes archives or exports. Delete those folders yourself.

Cleared rows are deleted from the database, but their bytes can stay in its files until SQLite
reuses the space.

## Limits

- Archives and exports are plain, unencrypted text. The plugin never removes them.
- A failed archive or export can leave an incomplete file behind.
- Sunbird does not force files to disk, so a power cut right after an archive can cost it, after
  its rows have left the database.
- Attachments are kept as names and Discord links, not as files, and the links expire.
- While the database cannot be written, changes wait in memory, and are lost if Discord quits.

## Phones

- Archiving and export are desktop only. The archive switch does nothing, and old history is deleted
  as usual.
- Deleted messages cannot be collapsed, and the red overlay is not drawn.
- There is no "(edited)" click and no toolbar button. With "Show edits in chat" off, earlier
  versions are only in the log.
- A message deleted before the plugin saw it, and not in Discord's cache, is removed as usual. The
  same holds on desktop with "Ignore my messages" on.

## Tests

Unit tests cover the date, text and markup helpers. The repository's `.cargo/config.toml` builds for
wasm, so run them from a directory outside it:

```sh
cargo +nightly-2026-11-20 test --locked --manifest-path <plugins>/Cargo.toml -p message-logger
```

Scenario tests run the built plugin in Sunbird's test harness, with no Discord running. They live in
the Sunbird repository (`crates/plugin-harness/tests/plugins/message_logger.rs`) and need nushell,
binaryen's `wasm-opt` and a Linux Discord binary. From a Sunbird checkout:

```sh
nu scripts/test-plugins.nu --linux <discord-phoenix> --plugins-repo <plugins> message_logger
```
