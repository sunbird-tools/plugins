# Message Logger

Keeps deleted messages, edit history and ghost pings on this device.

- **Deleted messages** stay in the chat in red, with when they were deleted.
- **Edit history** shows earlier versions under edited messages.
- **Ghost pings** are deleted messages that pinged you, by a mention or @everyone. They are kept even when the author, channel or server is on an ignore list. Bots are still ignored.
- **Removed attachments** stay in place when an edit takes them off a message.
- **Keep history across restarts** saves what is kept to this device. Turning it off erases what was saved.

## Credits

- Deleted and edited message logging, and the settings it uses, come from Vencord's MessageLogger and Equicord's MessageLogger, by Vencord and Equicord contributors. Both are GPL-3.0.
- Ghost-ping detection follows Equicord's MessageLoggerEnhanced, by Aria and keircn (GPL-3.0).
