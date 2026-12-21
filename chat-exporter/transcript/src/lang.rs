//! The words around the messages, in Discord's own wording.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Lang {
   #[default]
   En,
   De,
}

macro_rules! words {
   ($($name:ident: $en:literal | $de:literal),* $(,)?) => {
      impl Lang {$(
         #[must_use]
         pub const fn $name(self) -> &'static str {
            match self { Self::En => $en, Self::De => $de }
         }
      )*}
   };
}

words! {
   code: "en" | "de",
   edited: "(edited)" | "(bearbeitet)",
   edited_at: "Edited" | "Bearbeitet:",
   app: "APP" | "APP",
   official: "OFFICIAL" | "OFFIZIELL",
   fact_server: "Server" | "Server",
   fact_server_id: "Server ID" | "Server-ID",
   fact_category: "Category" | "Kategorie",
   fact_channel: "Channel" | "Kanal",
   fact_channel_id: "Channel ID" | "Kanal-ID",
   fact_thread: "Thread" | "Thread",
   fact_thread_id: "Thread ID" | "Thread-ID",
   fact_user: "User" | "Benutzer",
   fact_user_id: "User ID" | "Benutzer-ID",
   fact_webhook_id: "Webhook ID" | "Webhook-ID",
   fact_exported: "Exported" | "Exportiert",
   about_chat: "About This Chat" | "Über diesen Chat",
   page_about: "{chat}, exported from Discord on {date}" | "{chat}, aus Discord exportiert am {date}",
   copy: "Copy" | "Kopieren",
   server: "SERVER" | "SERVER",
   system: "SYSTEM" | "SYSTEM",
   theme: "Theme" | "Design",
   used: "used {command}" | "hat {command} verwendet",
   blocked: "has blocked a message in {channel}" | "hat eine Nachricht in {channel} blockiert",
   keyword: "Keyword" | "Stichwort",
   rule: "Rule" | "Regel",
   start_title: "Welcome to {name}!" | "Willkommen bei {name}!",
   start_text: "This is the start of the {name} channel." | "Das ist der Beginn des Kanals {name}.",
   start_direct: "This is the beginning of your direct message history with {name}." | "Das ist der Anfang deines Direktnachrichtenverlaufs mit {name}.",
   start_group: "Welcome to the beginning of the {name} group." | "Willkommen am Anfang der {name}-Gruppe.",
   started_by: "Started by {user}" | "Gestartet von {user}",
   join: "Join" | "Beitreten",
   view_poll: "View Poll" | "Umfrage ansehen",
   mute: "Mute" | "Stummschalten",
   fullscreen: "Full screen" | "Vollbild",
   expand: "Expand" | "Ausklappen",
   pinned_mark: "Pinned" | "Angepinnt",
   forwarded: "Forwarded" | "Weitergeleitet",
   spoiler: "SPOILER" | "SPOILER",
   reply_deleted: "Original message was deleted" | "Ursprüngliche Nachricht wurde gelöscht",
   reply_attachment: "Click to see attachment" | "Klicken, um Anhang anzuzeigen",
   reply_command: "Click to see command" | "Klicken, um Befehl anzuzeigen",
   reply_voice: "Click to see voice message" | "Klicken, um Sprachnachricht anzuzeigen",
   reply_message: "Click to see message" | "Klicken, um Nachricht anzuzeigen",
   reply_sticker: "Click to see sticker" | "Klicken, um Sticker anzuzeigen",
   see_thread: "See Thread ›" | "Thread anzeigen ›",
   thread_empty: "There are no recent messages in this thread." | "In diesem Thread gibt es keine aktuellen Nachrichten.",
   thread_missing: "The messages in this thread weren't exported." | "Die Nachrichten in diesem Thread wurden nicht exportiert.",
   poll_one: "Select one answer" | "Wähle eine Antwort aus",
   poll_many: "Select one or more answers" | "Wähle eine oder mehrere Antworten aus",
   poll_closed: "Poll closed" | "Umfrage geschlossen",
   unknown_user: "unknown-user" | "unbekannter-Benutzer",
   unknown_role: "unknown-role" | "unknown-role",
   unknown_channel: "unknown-channel" | "unbekannter-kanal",
   unsupported: "This message can't be shown here. Open it in Discord to see it." | "Diese Nachricht kann hier nicht dargestellt werden. Öffne sie in Discord, um sie zu sehen.",
   invite_to: "You've been invited to join a server" | "Du wurdest eingeladen, einem Server beizutreten",
   open_discord: "Open in Discord" | "In Discord öffnen",
   direct_message: "Direct message" | "Direktnachricht",
   download: "Download" | "Herunterladen",
   close: "Close" | "Schließen",
   play: "Play" | "Abspielen",
   channels_roles: "Channels & Roles" | "Kanäle & Rollen",
   browse_channels: "Browse Channels" | "Kanäle durchstöbern",
   server_guide: "Server Guide" | "Server-Anleitung",
   choose: "Make a selection" | "Triff eine Auswahl",
   posts: "Posts" | "Posts",
   original_poster: "Original Poster" | "Ursprünglicher Poster",
   search: "Search" | "Suchen",
   winner: "Winning answer" | "Gewinnende Antwort",
   tie: "The results were tied" | "Es gab ein Unentschieden",
   no_votes: "No votes" | "Keine Stimmen",
   sticker: "Sticker" | "Sticker",
   voice_message: "Voice message" | "Sprachnachricht",
   attachment: "Attachment" | "Anhang",
   poll: "Poll" | "Umfrage",
   exported_with: "Exported with Chat Exporter for Sunbird" | "Exportiert mit Chat Exporter für Sunbird",
}

impl Lang {
   /// Picks the language for a Discord locale such as `de` or `en-US`.
   #[must_use]
   pub fn from_locale(locale: &str) -> Self {
      if locale.starts_with("de") {
         Self::De
      } else {
         Self::En
      }
   }

   #[must_use]
   pub const fn month(self, month: u32) -> &'static str {
      const EN: [&str; 12] = [
         "January",
         "February",
         "March",
         "April",
         "May",
         "June",
         "July",
         "August",
         "September",
         "October",
         "November",
         "December",
      ];
      const DE: [&str; 12] = [
         "Januar",
         "Februar",
         "März",
         "April",
         "Mai",
         "Juni",
         "Juli",
         "August",
         "September",
         "Oktober",
         "November",
         "Dezember",
      ];
      let index = (month as usize + 11) % 12;
      match self {
         Self::En => EN[index],
         Self::De => DE[index],
      }
   }

   #[must_use]
   pub const fn weekday(self, day: u32) -> &'static str {
      const EN: [&str; 7] = [
         "Sunday",
         "Monday",
         "Tuesday",
         "Wednesday",
         "Thursday",
         "Friday",
         "Saturday",
      ];
      const DE: [&str; 7] = [
         "Sonntag",
         "Montag",
         "Dienstag",
         "Mittwoch",
         "Donnerstag",
         "Freitag",
         "Samstag",
      ];
      match self {
         Self::En => EN[day as usize % 7],
         Self::De => DE[day as usize % 7],
      }
   }

   /// `1 Message ›` on a thread's card.
   #[must_use]
   pub fn thread_count(self, count: u64) -> String {
      let shown = if count >= 100_000 {
         "100k+".to_owned()
      } else {
         count.to_string()
      };
      match (self, count) {
         (_, 0) => self.see_thread().to_owned(),
         (Self::En, 1) => "1 Message ›".to_owned(),
         (Self::En, _) => format!("{shown} Messages ›"),
         (Self::De, 1) => "1 Nachricht ›".to_owned(),
         (Self::De, _) => format!("{shown} Nachrichten ›"),
      }
   }

   #[must_use]
   pub fn messages(self, count: u64) -> String {
      match (self, count) {
         (Self::En, 1) => "1 message".to_owned(),
         (Self::En, _) => format!("{count} messages"),
         (Self::De, 1) => "1 Nachricht".to_owned(),
         (Self::De, _) => format!("{count} Nachrichten"),
      }
   }

   #[must_use]
   pub fn votes(self, count: u64) -> String {
      match (self, count) {
         (Self::En, 1) => "1 vote".to_owned(),
         (Self::En, _) => format!("{count} votes"),
         (Self::De, 1) => "1 Stimme".to_owned(),
         (Self::De, _) => format!("{count} Stimmen"),
      }
   }

   /// `1,234 Members`
   #[must_use]
   pub fn members(self, count: u64) -> String {
      match (self, count) {
         (Self::En, 1) => "1 Member".to_owned(),
         (Self::En, _) => format!("{} Members", self.grouped(count)),
         (Self::De, 1) => "1 Mitglied".to_owned(),
         (Self::De, _) => format!("{} Mitglieder", self.grouped(count)),
      }
   }

   #[must_use]
   pub fn online(self, count: u64) -> String {
      format!(
         "{} {}",
         self.grouped(count),
         if self == Self::En { "Online" } else { "online" }
      )
   }

   /// A number with its thousands set apart.
   #[must_use]
   pub fn grouped(self, number: u64) -> String {
      let digits = number.to_string();
      let mut out = String::new();
      for (at, digit) in digits.chars().enumerate() {
         if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(if self == Self::En { ',' } else { '.' });
         }
         out.push(digit);
      }
      out
   }

   /// How far away a moment is, as `<t:…:R>` shows it.
   #[must_use]
   pub fn relative(self, secs: i64) -> String {
      let away = secs.unsigned_abs();
      let (count, unit) = match away {
         0..45 => (away, 0),
         45..2_700 => (((away + 30) / 60).max(1), 1),
         2_700..79_200 => (((away + 1_800) / 3_600).max(1), 2),
         79_200..2_246_400 => (((away + 43_200) / 86_400).max(1), 3),
         2_246_400..27_648_000 => (((away + 1_296_000) / 2_592_000).max(1), 4),
         _ => (((away + 15_768_000) / 31_536_000).max(1), 5),
      };
      let many = usize::from(count != 1);
      match self {
         Self::En => {
            const UNITS: [[&str; 2]; 6] = [
               ["second", "seconds"],
               ["minute", "minutes"],
               ["hour", "hours"],
               ["day", "days"],
               ["month", "months"],
               ["year", "years"],
            ];
            let unit = UNITS[unit][many];
            if secs > 0 {
               format!("in {count} {unit}")
            } else {
               format!("{count} {unit} ago")
            }
         },
         Self::De => {
            const UNITS: [[&str; 2]; 6] = [
               ["Sekunde", "Sekunden"],
               ["Minute", "Minuten"],
               ["Stunde", "Stunden"],
               ["Tag", "Tagen"],
               ["Monat", "Monaten"],
               ["Jahr", "Jahren"],
            ];
            let unit = UNITS[unit][many];
            format!("{} {count} {unit}", if secs > 0 { "in" } else { "vor" })
         },
      }
   }
}
