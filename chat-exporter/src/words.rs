//! What the plugin says, in English and German.

use std::cell::Cell;

use transcript::lang::Lang;

use crate::{
   choice::{
      Language,
      Settings,
   },
   discord,
   sunbird::plugin::storage,
};

thread_local! {
   /// The account's language and whether it is British English.
   static ACCOUNT: Cell<Option<(Lang, bool)>> = const { Cell::new(None) };
}

const KEPT: &str = "account-language";

fn account() -> (Lang, bool) {
   ACCOUNT.get().unwrap_or_else(|| {
      let kept = storage::get(KEPT).unwrap_or_default();
      read(kept.trim_matches('"'))
   })
}

fn read(locale: &str) -> (Lang, bool) {
   (Lang::from_locale(locale), locale == "en-GB")
}

/// Whether English dates start with the day.
pub fn british() -> bool {
   match Settings::load().language {
      Language::Gb => true,
      Language::Auto => account().1,
      Language::En | Language::De => false,
   }
}

/// The language of the dialog and of the transcript's own words.
pub fn lang() -> Lang {
   match Settings::load().language {
      Language::En | Language::Gb => Lang::En,
      Language::De => Lang::De,
      Language::Auto => account().0,
   }
}

/// Asks Discord which language the account uses. True when that changes what
/// [`lang`] answers.
pub async fn refresh() -> bool {
   let before = lang();
   if let Ok(me) = discord::value("/users/@me").await {
      let locale = me["locale"].as_str().unwrap_or_default();
      ACCOUNT.set(Some(read(locale)));
      let _ = storage::set(KEPT, &format!("\"{locale}\""));
   }
   before != lang()
}

macro_rules! words {
   ($($name:ident: $en:literal | $de:literal),* $(,)?) => {
      pub trait Words {$(
         fn $name(self) -> &'static str;
      )*}

      impl Words for Lang {$(
         fn $name(self) -> &'static str {
            match self { Self::En => $en, Self::De => $de }
         }
      )*}
   };
}

words! {
   export_chat: "Export Chat" | "Chat exportieren",
   export_from_here: "Export From Here" | "Ab hier exportieren",
   command_about: "Save this chat as a file" | "Diesen Chat als Datei speichern",
   open_first: "Open a chat first, then export it." | "Öffne zuerst einen Chat, den du exportieren willst.",
   nothing_here: "There are no messages to export here." | "Hier gibt es keine Nachrichten zum Exportieren.",

   format: "Format" | "Format",
   format_html: "HTML" | "HTML",
   format_text: "Text" | "Text",
   range: "Messages" | "Nachrichten",
   everything: "All messages" | "Alle Nachrichten",
   last_day: "Last 24 hours" | "Letzte 24 Stunden",
   last_week: "Last 7 days" | "Letzte 7 Tage",
   last_month: "Last 30 days" | "Letzte 30 Tage",
   newest: "The newest messages" | "Die neuesten Nachrichten",
   between: "Between two dates" | "Zwischen zwei Tagen",
   since_message: "From the chosen message on" | "Ab der gewählten Nachricht",
   how_many: "How many" | "Wie viele",
   from: "From" | "Von",
   to: "To" | "Bis",
   date_hint: "MM/DD/YYYY" | "TT.MM.JJJJ",
   date_hint_gb: "DD/MM/YYYY" | "TT.MM.JJJJ",
   date_wrong_gb: "That isn't a date. Write it like 31/12/2026." | "Das ist kein Datum. Schreib es wie 31.12.2026.",
   date_wrong: "That isn't a date. Write it like 12/31/2026." | "Das ist kein Datum. Schreib es wie 31.12.2026.",
   date_order: "The first day is after the last one." | "Der erste Tag liegt nach dem letzten.",
   count_wrong: "Enter how many messages to export." | "Gib ein, wie viele Nachrichten exportiert werden sollen.",
   media: "Pictures, videos and files" | "Bilder, Videos und Dateien",
   media_folder: "Next to the page, in a new folder" | "Neben der Seite, in einem neuen Ordner",
   media_inside: "Inside the page, as one file" | "In der Seite, als eine einzige Datei",
   media_online: "Not saved, only linked" | "Nicht speichern, nur verlinken",
   media_online_hint: "Discord's links to files stop working after about a day." | "Discords Links zu Dateien funktionieren nur etwa einen Tag.",
   look: "Theme" | "Design",
   threads: "Include threads" | "Threads mit exportieren",
   export: "Export" | "Exportieren",
   cancel: "Cancel" | "Abbrechen",
   stop: "Cancel Export" | "Export abbrechen",
   again: "Export again" | "Neuer Export",
   reveal: "Show in Folder" | "Im Ordner anzeigen",

   preparing: "Getting ready…" | "Wird vorbereitet…",
   may_close: "You can close this window. The export goes on in the background." | "Du kannst dieses Fenster schließen. Der Export läuft im Hintergrund weiter.",
   done: "Export finished" | "Export fertig",
   failed: "The export didn't work" | "Der Export hat nicht geklappt",
   stopped: "Export cancelled" | "Export abgebrochen",

   not_signed_in: "Discord isn't connected yet. Try again in a moment." | "Discord ist noch nicht verbunden. Versuch es gleich noch einmal.",
   no_access: "You aren't allowed to read these messages." | "Du darfst diese Nachrichten nicht lesen.",
   gone: "Discord doesn't know this chat." | "Discord kennt diesen Chat nicht.",
   offline: "Discord can't be reached. Check your connection." | "Discord ist nicht erreichbar. Prüfe deine Verbindung.",
   cant_save: "The file couldn't be saved. The disk may be full." | "Die Datei konnte nicht gespeichert werden. Vielleicht ist die Festplatte voll.",
   name_taken: "There is already a file with this name. Export again and pick another one." | "Es gibt schon eine Datei mit diesem Namen. Exportiere noch einmal und nimm einen anderen.",
   no_window: "The window for saving didn't open. On Linux it needs Zenity or KDialog." | "Das Fenster zum Speichern ging nicht auf. Unter Linux braucht es Zenity oder KDialog.",
   no_folder: "The folder couldn't be opened." | "Der Ordner konnte nicht geöffnet werden.",
   left: "What was saved until then is still there:" | "Was bis dahin gespeichert wurde, ist noch da:",

   set_button: "Button next to the message box" | "Knopf neben dem Textfeld",
   set_button_about: "Without it, export from a channel's menu or with /export." | "Ohne ihn exportierst du über das Kanalmenü oder mit /export.",
   set_largest: "Largest file to save, in MB" | "Größte Datei, die gespeichert wird, in MB",
   set_largest_about: "Anything larger stays a link. At most 64." | "Alles Größere bleibt ein Link. Höchstens 64.",
   set_clock: "Clock" | "Uhrzeit",
   set_clock_auto: "Same as the language" | "Passend zur Sprache",
   set_clock_12: "12 hours" | "12 Stunden",
   set_clock_24: "24 hours" | "24 Stunden",
   set_language: "Language" | "Sprache",
   set_language_auto: "Same as Discord" | "Wie Discord",
}

fn many(lang: Lang, count: u64, en: [&str; 2], de: [&str; 2]) -> String {
   let words = if lang == Lang::De { de } else { en };
   format!("{} {}", lang.grouped(count), words[usize::from(count != 1)])
}

pub fn messages(lang: Lang, count: u64) -> String {
   many(lang, count, ["message", "messages"], [
      "Nachricht",
      "Nachrichten",
   ])
}

pub fn files(lang: Lang, count: u64) -> String {
   many(lang, count, ["file", "files"], ["Datei", "Dateien"])
}

pub fn threads(lang: Lang, count: u64) -> String {
   many(lang, count, ["thread", "threads"], ["Thread", "Threads"])
}

/// Says which part of a chat a page holds.
pub fn part(lang: Lang, from: &str, to: &str) -> String {
   match lang {
      Lang::En => format!("This export holds the messages from {from} to {to}."),
      Lang::De => format!("Dieser Export enthält die Nachrichten vom {from} bis zum {to}."),
   }
}

/// Says that some files stayed online.
pub fn missed(lang: Lang, count: u64) -> String {
   let files = files(lang, count);
   match lang {
      Lang::En if count == 1 => format!("{files} couldn't be saved and stayed a link."),
      Lang::En => format!("{files} couldn't be saved and stayed links."),
      Lang::De if count == 1 => {
         format!("{files} konnte nicht gespeichert werden und blieb ein Link.")
      },
      Lang::De => format!("{files} konnten nicht gespeichert werden und blieben Links."),
   }
}
