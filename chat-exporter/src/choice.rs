//! The settings page, and what the dialog was last set to.

use serde::{
   Deserialize,
   Serialize,
};
use transcript::html::Theme;

use crate::{
   sunbird::plugin::{
      settings::{
         self,
         Choice,
         Kind,
         Select,
         Spec,
         SwitchSpec,
         Value,
      },
      storage,
   },
   words::{
      self,
      Words as _,
   },
};

pub const LANGUAGE: &str = "language";
pub const BUTTON: &str = "box";
const LARGEST: &str = "largest";
const CLOCK: &str = "clock";

/// The most the host downloads at once.
const LARGEST_MB: f64 = 64.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
   Auto,
   En,
   Gb,
   De,
}

/// Everything on the settings page.
pub struct Settings {
   /// The button next to the message box.
   pub button:   bool,
   /// In bytes.
   pub largest:  u64,
   /// `None` goes by the language.
   pub hours24:  Option<bool>,
   pub language: Language,
}

fn switch(key: &str, default: bool) -> bool {
   if let Value::Switch(on) = settings::get(key) {
      on
   } else {
      default
   }
}

fn text(key: &str) -> String {
   if let Value::Text(text) = settings::get(key) {
      text
   } else {
      String::new()
   }
}

impl Settings {
   pub fn load() -> Self {
      let largest = if let Value::Number(mb) = settings::get(LARGEST) {
         mb
      } else {
         LARGEST_MB
      };
      #[expect(
         clippy::cast_possible_truncation,
         clippy::cast_sign_loss,
         reason = "clamped to 64 MB"
      )]
      let largest = (largest.clamp(0.0, LARGEST_MB) * 1_048_576.0) as u64;
      Self {
         button: switch(BUTTON, true),
         largest,
         hours24: match text(CLOCK).as_str() {
            "12" => Some(false),
            "24" => Some(true),
            _ => None,
         },
         language: match text(LANGUAGE).as_str() {
            "en" => Language::En,
            "en-GB" => Language::Gb,
            "de" => Language::De,
            _ => Language::Auto,
         },
      }
   }
}

/// Puts the settings page up in the current language.
pub fn define() {
   let lang = words::lang();
   let spec = |key: &str, title: &str, about: &str, kind| {
      Spec {
         key: key.to_owned(),
         title: title.to_owned(),
         description: (!about.is_empty()).then(|| about.to_owned()),
         kind,
      }
   };
   let select = |options: &[(&str, &str)]| {
      let options = options.iter();
      let options = options.map(|(value, label)| {
         Choice {
            value: (*value).to_owned(),
            label: (*label).to_owned(),
         }
      });
      Kind::Select(Select {
         options: options.collect(),
         default: "auto".to_owned(),
      })
   };
   let switch = |default| {
      Kind::Switch(SwitchSpec {
         default,
         holds: None,
      })
   };
   settings::define(&[
      spec(
         BUTTON,
         lang.set_button(),
         lang.set_button_about(),
         switch(true),
      ),
      spec(
         LARGEST,
         lang.set_largest(),
         lang.set_largest_about(),
         Kind::Number(LARGEST_MB),
      ),
      spec(
         CLOCK,
         lang.set_clock(),
         "",
         select(&[
            ("auto", lang.set_clock_auto()),
            ("12", lang.set_clock_12()),
            ("24", lang.set_clock_24()),
         ]),
      ),
      spec(
         LANGUAGE,
         lang.set_language(),
         "",
         select(&[
            ("auto", lang.set_language_auto()),
            ("en", "English (US)"),
            ("en-GB", "English (UK)"),
            ("de", "Deutsch"),
         ]),
      ),
   ]);
}

macro_rules! named {
   ($(#[$doc:meta])* $name:ident { $first:ident = $first_text:literal $(, $variant:ident = $text:literal)* $(,)? }) => {
      $(#[$doc])*
      #[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
      pub enum $name {
         #[default]
         #[serde(rename = $first_text)]
         $first,
         $(#[serde(rename = $text)] $variant,)*
      }

      impl $name {
         pub const fn id(self) -> &'static str {
            match self { Self::$first => $first_text, $(Self::$variant => $text,)* }
         }

         pub fn of(id: &str) -> Self {
            match id { $($text => Self::$variant,)* _ => Self::$first }
         }
      }
   };
}

named! { Format { Html = "html", Text = "txt", Json = "json", Csv = "csv" } }

named! {
   /// Which messages to export.
   Span { All = "all", Day = "day", Week = "week", Month = "month", Newest = "newest", Dates = "dates", Message = "message" }
}

named! {
   /// Where pictures and files go.
   Keep { Folder = "folder", Inside = "inside", Online = "online" }
}

/// What the dialog is set to. Kept between exports.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Picked {
   pub format:  Format,
   pub span:    Span,
   pub count:   String,
   #[serde(skip)]
   pub from:    String,
   #[serde(skip)]
   pub to:      String,
   pub keep:    Keep,
   pub theme:   String,
   pub threads: bool,
   /// The message "Export From Here" was pressed on.
   #[serde(skip)]
   pub message: Option<u64>,
}

impl Default for Picked {
   fn default() -> Self {
      Self {
         format:  Format::Html,
         span:    Span::All,
         count:   "100".to_owned(),
         from:    String::new(),
         to:      String::new(),
         keep:    Keep::Folder,
         theme:   Theme::Dark.id().to_owned(),
         threads: true,
         message: None,
      }
   }
}

const KEPT: &str = "last-choice";

impl Picked {
   pub fn load() -> Self {
      let mut kept: Self = storage::get(KEPT)
         .and_then(|json| serde_json::from_str(&json).ok())
         .unwrap_or_default();
      if kept.span == Span::Message {
         kept.span = Span::All;
      }
      kept
   }

   pub fn save(&self) {
      if let Ok(json) = serde_json::to_string(self) {
         let _ = storage::set(KEPT, &json);
      }
   }

   pub fn theme(&self) -> Theme {
      THEMES
         .into_iter()
         .find(|theme| theme.id() == self.theme)
         .unwrap_or_default()
   }
}

pub const THEMES: [Theme; 4] = [Theme::Light, Theme::Ash, Theme::Dark, Theme::Onyx];
