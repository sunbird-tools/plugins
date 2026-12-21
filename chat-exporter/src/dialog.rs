//! The export dialog: what to export, how far it is, and what came out.

use std::cell::{
   Cell,
   RefCell,
};

use transcript::{
   html::Theme,
   lang::Lang,
   time::days,
};

use crate::{
   Hook,
   choice::{
      Format,
      Keep,
      Picked,
      Span,
      THEMES,
   },
   discord::Fail,
   export::{
      self,
      Broken,
      Progress,
      Range,
      Report,
   },
   exports::sunbird::plugin::ui_handler::Event,
   sunbird::plugin::ui::{
      Align,
      Button,
      ButtonStyle,
      Checkbox,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      Mounted,
      Node,
      Progress as Bar,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      notify,
      open_dialog,
      toast,
   },
   words::{
      self,
      Words as _,
   },
};

/// What the dialog shows.
#[derive(Clone)]
enum Stage {
   Form(Option<String>),
   Running,
   Done(Report),
   Failed(Broken),
}

/// The dialog on screen.
struct View {
   _dialog: Mounted,
   root:    Node,
   body:    Node,
   footer:  Node,
   buttons: Vec<Node>,
   /// The bar and the two lines under it, while an export runs.
   live:    Option<(Option<Node>, Node, Node)>,
}

struct State {
   channel: u64,
   picked:  Picked,
   stage:   Stage,
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
   static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
   /// The user asked the running export to end.
   static STOP: Cell<bool> = const { Cell::new(false) };
}

const fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn column(gap: Space) -> Result<Node, UiError> {
   Node::create(
      Hook::Still.into(),
      &Component::Column(stack(gap, Align::Stretch)),
   )
}

fn text(value: &str, style: TextStyle) -> Component {
   Component::Text(Text {
      value: value.to_owned(),
      style,
      color: None,
   })
}

fn line(value: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(Hook::Still.into(), &text(value, style))
}

fn button(tag: Hook, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   let button = Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   };
   Node::create(tag.into(), &Component::Button(button))
}

fn entries(entries: &[(&str, &str)], selected: &str) -> Select {
   let entry = |&(value, label): &(&str, &str)| {
      SelectEntry {
         value: value.to_owned(),
         label: label.to_owned(),
      }
   };
   Select {
      entries:  entries.iter().map(entry).collect(),
      selected: Some(selected.to_owned()),
   }
}

/// Discord's segmented control, or a dropdown on builds without it.
fn segmented(tag: Hook, select: &Select) -> Result<Node, UiError> {
   Node::create_segmented(tag.into(), select).or_else(|_| Node::create_select(tag.into(), select))
}

fn input(tag: Hook, value: &str, placeholder: &str) -> Result<Node, UiError> {
   let input = Input {
      initial:     value.to_owned(),
      placeholder: placeholder.to_owned(),
      style:       InputStyle::Plain,
      multiline:   false,
   };
   Node::create(tag.into(), &Component::Input(input))
}

/// A label with a control under it.
fn field(into: &Node, label: &str, control: &Node) -> Result<(), UiError> {
   let group = column(Space::Xs)?;
   group.insert(&line(label, TextStyle::Label)?, None);
   group.insert(control, None);
   into.insert(&group, None);
   Ok(())
}

fn form(picked: &Picked, wrong: Option<&str>, lang: Lang) -> Result<Node, UiError> {
   let body = column(Space::Lg)?;
   let formats = [
      (Format::Html.id(), lang.format_html()),
      (Format::Text.id(), lang.format_text()),
      (Format::Json.id(), "JSON"),
      (Format::Csv.id(), "CSV"),
   ];
   field(
      &body,
      lang.format(),
      &segmented(Hook::Format, &entries(&formats, picked.format.id()))?,
   )?;

   let mut spans = vec![
      (Span::All.id(), lang.everything()),
      (Span::Day.id(), lang.last_day()),
      (Span::Week.id(), lang.last_week()),
      (Span::Month.id(), lang.last_month()),
      (Span::Newest.id(), lang.newest()),
      (Span::Dates.id(), lang.between()),
   ];
   if picked.message.is_some() {
      spans.insert(0, (Span::Message.id(), lang.since_message()));
   }
   let select = Node::create_select(Hook::Span.into(), &entries(&spans, picked.span.id()))?;
   field(&body, lang.range(), &select)?;
   match picked.span {
      Span::Newest => {
         field(
            &body,
            lang.how_many(),
            &input(Hook::Count, &picked.count, "100")?,
         )?
      },
      Span::Dates => {
         let hint = if words::british() {
            lang.date_hint_gb()
         } else {
            lang.date_hint()
         };
         let row = Node::create(
            Hook::Still.into(),
            &Component::Row(stack(Space::Md, Align::Stretch)),
         )?;
         field(&row, lang.from(), &input(Hook::From, &picked.from, hint)?)?;
         field(&row, lang.to(), &input(Hook::To, &picked.to, hint)?)?;
         body.insert(&row, None);
      },
      _ => {},
   }

   if picked.format == Format::Html {
      let keeps = [
         (Keep::Folder.id(), lang.media_folder()),
         (Keep::Inside.id(), lang.media_inside()),
         (Keep::Online.id(), lang.media_online()),
      ];
      let select = Node::create_select(Hook::Media.into(), &entries(&keeps, picked.keep.id()))?;
      field(&body, lang.media(), &select)?;
      if picked.keep == Keep::Online {
         body.insert(&line(lang.media_online_hint(), TextStyle::Muted)?, None);
      }
      let themes = THEMES.map(|theme| {
         let name = match theme {
            Theme::Light => "Light",
            Theme::Ash => "Ash",
            Theme::Dark => "Dark",
            Theme::Onyx => "Onyx",
         };
         (theme.id(), name)
      });
      field(
         &body,
         lang.look(),
         &segmented(Hook::Theme, &entries(&themes, picked.theme().id()))?,
      )?;
   }

   let label = lang.threads().to_owned();
   let threads = Node::create_checkbox(Hook::Threads.into(), &Checkbox {
      label:   label.clone(),
      checked: picked.threads,
   })
   .or_else(|_| {
      Node::create(
         Hook::Threads.into(),
         &Component::Toggle(Toggle {
            label,
            on: picked.threads,
         }),
      )
   })?;
   body.insert(&threads, None);
   if let Some(wrong) = wrong {
      let mut warning = Text {
         value: wrong.to_owned(),
         style: TextStyle::Body,
         color: None,
      };
      warning.color = Some(0x00F2_3F43);
      body.insert(
         &Node::create(Hook::Still.into(), &Component::Text(warning))?,
         None,
      );
   }
   Ok(body)
}

/// The two lines under the bar.
fn told(progress: Progress, lang: Lang) -> (String, String) {
   if progress.messages == 0 {
      return (lang.preparing().to_owned(), String::new());
   }
   let mut counts = words::messages(lang, progress.messages);
   if progress.files > 0 {
      counts = format!("{counts} · {}", words::files(lang, progress.files));
   }
   let at = progress
      .at
      .map(|at| export::clock().long_date(at))
      .unwrap_or_default();
   (counts, at)
}

fn bar(part: f32, lang: Lang) -> Bar {
   Bar {
      value: part.clamp(0.0, 1.0),
      label: lang.export_chat().to_owned(),
   }
}

type Body = (
   Node,
   Vec<(Hook, &'static str, ButtonStyle)>,
   Option<(Option<Node>, Node, Node)>,
);

fn body(state: &State, lang: Lang) -> Result<Body, UiError> {
   use ButtonStyle::{
      Danger,
      Primary,
      Secondary,
   };
   Ok(match &state.stage {
      Stage::Form(wrong) => {
         (
            form(&state.picked, wrong.as_deref(), lang)?,
            vec![
               (Hook::Cancel, lang.cancel(), Secondary),
               (Hook::Export, lang.export(), Primary),
            ],
            None,
         )
      },
      Stage::Running => {
         let body = column(Space::Md)?;
         let (counts, at) = told(Progress::default(), lang);
         let bar = Node::create_progress(Hook::Still.into(), &bar(0.0, lang)).ok();
         let counts = line(&counts, TextStyle::Body)?;
         let at = line(&at, TextStyle::Muted)?;
         if let Some(bar) = &bar {
            body.insert(bar, None);
         }
         body.insert(&counts, None);
         body.insert(&at, None);
         body.insert(&line(lang.may_close(), TextStyle::Muted)?, None);
         (
            body,
            vec![(Hook::Stop, lang.stop(), Danger)],
            Some((bar, counts, at)),
         )
      },
      Stage::Done(report) => {
         let body = column(Space::Sm)?;
         body.insert(&line(lang.done(), TextStyle::Heading)?, None);
         body.insert(&line(&summary(report, lang), TextStyle::Body)?, None);
         if report.missed > 0 {
            body.insert(
               &line(&words::missed(lang, report.missed), TextStyle::Muted)?,
               None,
            );
         }
         body.insert(&line(&report.saved.name, TextStyle::Muted)?, None);
         let buttons = if report.saved.folder.is_some() {
            vec![
               (Hook::Again, lang.again(), Secondary),
               (Hook::Reveal, lang.reveal(), Primary),
            ]
         } else {
            vec![(Hook::Again, lang.again(), Primary)]
         };
         (body, buttons, None)
      },
      Stage::Failed(Broken { fail, left }) => {
         let body = column(Space::Sm)?;
         let title = if *fail == Fail::Stopped {
            lang.stopped()
         } else {
            lang.failed()
         };
         body.insert(&line(title, TextStyle::Heading)?, None);
         if *fail != Fail::Stopped {
            body.insert(&line(&fail.text(lang), TextStyle::Body)?, None);
         }
         if let Some(left) = left {
            body.insert(
               &line(&format!("{} {}", lang.left(), left.name), TextStyle::Muted)?,
               None,
            );
         }
         let mut buttons = vec![
            (Hook::Cancel, lang.cancel(), Secondary),
            (Hook::Again, lang.again(), Primary),
         ];
         if left.as_ref().is_some_and(|left| left.folder.is_some()) {
            buttons.insert(1, (Hook::Reveal, lang.reveal(), Secondary));
         }
         (body, buttons, None)
      },
   })
}

fn summary(report: &Report, lang: Lang) -> String {
   let mut parts = vec![words::messages(lang, report.messages)];
   if report.threads > 0 {
      parts.push(words::threads(lang, report.threads));
   }
   if report.files > 0 {
      parts.push(words::files(lang, report.files));
   }
   parts.join(" · ")
}

/// Brings the dialog in line with the state, opening it when it isn't up.
fn draw() -> Result<(), UiError> {
   let lang = words::lang();
   let drawn = STATE
      .with_borrow(|state| state.as_ref().map(|state| body(state, lang)))
      .transpose()?;
   let Some((body, buttons, live)) = drawn else {
      return Ok(());
   };
   let buttons = buttons
      .into_iter()
      .map(|(tag, label, style)| button(tag, label, style))
      .collect::<Result<Vec<_>, _>>()?;
   let up = VIEW.with_borrow_mut(|view| {
      let Some(view) = view else { return false };
      view.root.remove(&view.body);
      view.root.insert(&body, None);
      for old in &view.buttons {
         view.footer.remove(old);
      }
      for new in &buttons {
         view.footer.insert(new, None);
      }
      true
   });
   if up {
      VIEW.with_borrow_mut(|view| {
         if let Some(view) = view {
            view.body = body;
            view.buttons = buttons;
            view.live = live;
         }
      });
      return Ok(());
   }
   let root = Node::create(
      Hook::Dialog.into(),
      &Component::Column(stack(Space::None, Align::Stretch)),
   )?;
   root.insert(&body, None);
   let footer = Node::create(
      Hook::Still.into(),
      &Component::Row(stack(Space::Sm, Align::End)),
   )?;
   for button in &buttons {
      footer.insert(button, None);
   }
   let dialog = Dialog {
      title:    lang.export_chat().to_owned(),
      subtitle: None,
      size:     DialogSize::Medium,
   };
   let dialog = open_dialog(&dialog, &root, Some(&footer))?;
   VIEW.set(Some(View {
      _dialog: dialog,
      root,
      body,
      footer,
      buttons,
      live,
   }));
   Ok(())
}

fn show() {
   if let Err(err) = draw() {
      toast(err.name());
   }
}

fn running() -> bool {
   STATE.with_borrow(|state| {
      state
         .as_ref()
         .is_some_and(|state| matches!(state.stage, Stage::Running))
   })
}

/// Opens the dialog for a channel, or shows the export that is already running.
pub async fn open(channel: Option<u64>, message: Option<u64>) {
   if !running() {
      let Some(channel) = channel else {
         toast(words::lang().open_first());
         return;
      };
      // The account's language may not have been known when Discord started.
      words::refresh().await;
      let mut picked = Picked::load();
      picked.message = message;
      if message.is_some() {
         picked.span = Span::Message;
      }
      STATE.set(Some(State {
         channel,
         picked,
         stage: Stage::Form(None),
      }));
   }
   VIEW.take();
   show();
}

/// Reads a day such as `31.12.2026`, `12/31/2026` or `2026-12-31` as its first
/// moment.
fn day(text: &str, next: i64, british: bool) -> Option<i64> {
   let parts: Vec<i64> = text
      .trim()
      .split(['.', '/', '-'])
      .map(|part| part.trim().parse().ok())
      .collect::<Option<_>>()?;
   let [a, b, c] = parts.as_slice() else {
      return None;
   };
   let (year, month, day) = if text.contains('.') || (british && text.contains('/')) {
      (*c, *b, *a)
   } else if text.contains('/') {
      (*c, *a, *b)
   } else {
      (*a, *b, *c)
   };
   let year = if (0..100).contains(&year) {
      year + 2000
   } else {
      year
   };
   if !(2015..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
      return None;
   }
   let number = days(year, u32::try_from(month).ok()?, u32::try_from(day).ok()?) + next;
   let utc = number * 86_400_000;
   // The offset at that moment, not now: clocks change twice a year.
   Some(utc - i64::from(export::offset(utc)) * 60_000)
}

fn range(picked: &Picked, lang: Lang) -> Result<Range, &'static str> {
   const DAY: i64 = 86_400_000;
   let since = |days| Ok(Range::between(export::now() - days * DAY, None));
   match picked.span {
      Span::All => Ok(Range::default()),
      Span::Day => since(1),
      Span::Week => since(7),
      Span::Month => since(30),
      Span::Newest => {
         let count = picked
            .count
            .trim()
            .replace(['.', ','], "")
            .parse()
            .ok()
            .filter(|count| *count > 0);
         Ok(Range {
            newest: Some(count.ok_or_else(|| lang.count_wrong())?),
            ..Range::default()
         })
      },
      Span::Dates => {
         let british = words::british();
         let wrong = if british {
            lang.date_wrong_gb()
         } else {
            lang.date_wrong()
         };
         let empty = |text: &str| text.trim().is_empty();
         if empty(&picked.from) && empty(&picked.to) {
            return Err(wrong);
         }
         let read = |text: &str, next| {
            match empty(text) {
               true => Ok(None),
               false => day(text, next, british).map(Some).ok_or(wrong),
            }
         };
         // The last day counts in full.
         let (from, to) = (read(&picked.from, 0)?, read(&picked.to, 1)?);
         if let (Some(from), Some(to)) = (from, to)
            && from >= to
         {
            return Err(lang.date_order());
         }
         let mut range = Range::between(from.unwrap_or(0), to);
         if from.is_none() {
            range.after = 0;
         }
         Ok(range)
      },
      Span::Message => {
         let id = picked.message.unwrap_or(0);
         Ok(Range {
            after: id.saturating_sub(1),
            ..Range::default()
         })
      },
   }
}

/// Moves the bar, unless the export was told to stop.
fn watch(progress: Progress) -> Result<(), Fail> {
   if STOP.get() {
      return Err(Fail::Stopped);
   }
   let lang = words::lang();
   VIEW.with_borrow(|view| {
      let Some((bar_node, counts, at)) = view.as_ref().and_then(|view| view.live.as_ref()) else {
         return;
      };
      let (count, date) = told(progress, lang);
      if let Some(node) = bar_node {
         let _ = node.update_progress(&bar(progress.part, lang));
      }
      let _ = counts.update(&text(&count, TextStyle::Body));
      let _ = at.update(&text(&date, TextStyle::Muted));
   });
   Ok(())
}

async fn start() {
   let lang = words::lang();
   let Some((channel, picked)) = STATE.with_borrow(|state| {
      state
         .as_ref()
         .map(|state| (state.channel, state.picked.clone()))
   }) else {
      return;
   };
   let range = match range(&picked, lang) {
      Ok(range) => range,
      Err(wrong) => {
         go(Stage::Form(Some(wrong.to_owned())));
         return;
      },
   };
   picked.save();
   STOP.set(false);
   go(Stage::Running);
   let done = export::run(channel, &picked, range, &watch).await;
   let shown = VIEW.with_borrow(Option::is_some);
   let stage = match done {
      Ok(report) => {
         if !shown {
            notify(lang.done(), Some(&summary(&report, lang)), false);
         }
         Stage::Done(report)
      },
      Err(Broken {
         fail: Fail::NoPlace,
         ..
      }) => Stage::Form(None),
      Err(broken) => {
         if !shown && broken.fail != Fail::Stopped {
            notify(lang.failed(), Some(&broken.fail.text(lang)), false);
         }
         Stage::Failed(broken)
      },
   };
   if shown {
      go(stage);
   } else {
      // Closed while it ran: the next press starts fresh.
      STATE.take();
   }
}

fn go(stage: Stage) {
   STATE.with_borrow_mut(|state| {
      if let Some(state) = state {
         state.stage = stage;
      }
   });
   show();
}

fn pick(change: impl FnOnce(&mut Picked)) {
   STATE.with_borrow_mut(|state| {
      if let Some(state) = state {
         change(&mut state.picked);
      }
   });
}

fn close() {
   VIEW.take();
   if !running() {
      STATE.take();
   }
}

/// Shows the folder of the export on screen.
async fn reveal() {
   let folder = STATE.with_borrow(|state| {
      match state.as_ref().map(|state| &state.stage) {
         Some(
            Stage::Done(Report { saved, .. })
            | Stage::Failed(Broken {
               left: Some(saved), ..
            }),
         ) => saved.folder.clone(),
         _ => None,
      }
   });
   if let Some(folder) = folder
      && folder.show().await.is_err()
   {
      toast(words::lang().no_folder());
   }
}

/// Handles everything that happens in the dialog.
pub async fn on(tag: Hook, event: Event) {
   match (tag, event) {
      (Hook::Dialog, Event::Dismissed) | (Hook::Cancel, Event::Press) => close(),
      (Hook::Export, Event::Press) if !running() => start().await,
      (Hook::Stop, Event::Press) => STOP.set(true),
      (Hook::Again, Event::Press) => go(Stage::Form(None)),
      (Hook::Reveal, Event::Press) => reveal().await,
      // These change which fields there are.
      (Hook::Format, Event::Input(id)) => {
         pick(|picked| picked.format = Format::of(&id));
         go(Stage::Form(None));
      },
      (Hook::Span, Event::Input(id)) => {
         pick(|picked| picked.span = Span::of(&id));
         go(Stage::Form(None));
      },
      (Hook::Media, Event::Input(id)) => {
         pick(|picked| picked.keep = Keep::of(&id));
         go(Stage::Form(None));
      },
      (Hook::Theme, Event::Input(id)) => pick(|picked| picked.theme = id),
      (Hook::Threads, Event::Toggled(on)) => pick(|picked| picked.threads = on),
      (Hook::Count, Event::Input(text)) => pick(|picked| picked.count = text),
      (Hook::From, Event::Input(text)) => pick(|picked| picked.from = text),
      (Hook::To, Event::Input(text)) => pick(|picked| picked.to = text),
      (Hook::Count | Hook::From | Hook::To, Event::Submit(_)) if !running() => start().await,
      _ => {},
   }
}
