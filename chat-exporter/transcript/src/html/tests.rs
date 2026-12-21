use serde_json::Value;

use super::*;
use crate::{
   lang::Lang,
   sample::Sample,
};

fn look(lang: Lang, now: i64) -> Look {
   let clock = Clock {
      offset: |_| 0,
      lang,
      hours24: false,
      british: false,
   };
   Look {
      theme: Theme::Dark,
      clock,
      now,
      fonts: Vec::new(),
      nonce: "n0nce".to_owned(),
   }
}

fn whole(sample: &Sample, lang: Lang, media: &dyn Media, batch: usize) -> String {
   let mut html = Html::new(look(lang, sample.now));
   let mut out = html.open(&sample.book, media, "");
   for messages in sample.messages.chunks(batch) {
      out += &html.page(messages, &sample.book, media);
   }
   out += &html.end_channel();
   out += &html.open_thread(&sample.thread, &sample.book, media);
   out += &html.page(&sample.thread_messages, &sample.book, media);
   out += &html.close_thread();
   out + &html.close()
}

/// The page without its styles, scripts and icons.
fn body(page: &str) -> &str {
   let from = page
      .find("<div class=\"app\">")
      .expect("the page has a body");
   let to = page.find("<script nonce").expect("the page has its script");
   &page[from..to]
}

#[test]
fn every_message_is_on_the_page_once() {
   let sample = Sample::load();
   let page = whole(&sample, Lang::En, &Online, 100);
   for message in sample.messages.iter().chain(&sample.thread_messages) {
      assert_eq!(
         page.matches(&format!(" id=\"m{}\"", message.id)).count(),
         1,
         "{}",
         message.id
      );
   }
}

#[test]
fn batches_join_without_a_seam() {
   let sample = Sample::load();
   let heads = |page: &str| {
      (
         page.matches("class=\"head\"").count(),
         page.matches("class=\"day\"").count(),
      )
   };
   let one = whole(&sample, Lang::En, &Online, 100);
   let many = whole(&sample, Lang::En, &Online, 1);
   assert_eq!(heads(&one), heads(&many));
}

#[test]
fn tags_are_closed_in_order() {
   let sample = Sample::load();
   for lang in [Lang::En, Lang::De] {
      let page = whole(&sample, lang, &Online, 10);
      balanced(body(&page));
      for word in [
         "user", "name", "channel", "command", "role", "count", "server", "title",
      ] {
         assert!(
            !body(&page).contains(&format!("{{{word}}}")),
            "{word} was never filled in"
         );
      }
   }
}

/// Fails on a tag that closes something other than what was opened last.
fn balanced(html: &str) {
   const VOID: [&str; 4] = ["img", "input", "br", "hr"];
   let mut open: Vec<&str> = Vec::new();
   for part in html.split('<').skip(1) {
      let tag = part.split('>').next().unwrap_or_default();
      let name = tag
         .trim_start_matches('/')
         .split([' ', '/'])
         .next()
         .unwrap_or_default();
      if tag.starts_with('/') {
         assert_eq!(open.pop(), Some(name), "before {:.80}", part);
      } else if !tag.ends_with('/') && !VOID.contains(&name) {
         open.push(name);
      }
   }
   // The script follows inside the body, which the caller cut off.
   assert_eq!(open, Vec::<&str>::new());
}

/// Puts hostile text wherever a person or a bot could.
fn poison(value: &mut Value, key: &str) {
   const KEEP: [&str; 14] = [
      "id",
      "channel_id",
      "guild_id",
      "message_id",
      "parent_id",
      "owner_id",
      "timestamp",
      "edited_timestamp",
      "ended_timestamp",
      "expiry",
      "type",
      "roles",
      "mention_roles",
      "me",
   ];
   match value {
      Value::String(text) if !KEEP.contains(&key) => {
         *text = if key.contains("url") {
            "javascript:alert(1)//\"><script>evil()</script>".to_owned()
         } else {
            format!("{text}\"'><script>evil()</script><img src=x onerror=evil()>")
         };
      },
      Value::Array(items) => items.iter_mut().for_each(|item| poison(item, key)),
      Value::Object(fields) => {
         for (key, field) in fields {
            poison(field, key);
         }
      },
      _ => {},
   }
}

#[test]
fn nothing_from_a_message_becomes_markup() {
   let mut file: Value =
      serde_json::from_str(include_str!("../../fixtures/showcase.json")).unwrap();
   poison(&mut file, "");
   let sample = Sample::read(&file.to_string()).unwrap();
   let page = whole(&sample, Lang::En, &Online, 100);
   let body = body(&page);
   balanced(body);
   // Its own list of people is the only block, and no name ends it early.
   let (body, people) = body
      .split_once("<script type=\"application/json\" id=\"people\"")
      .unwrap();
   let (people, rest) = people.split_once("</script>").unwrap();
   assert_eq!(rest.trim(), "");
   let people = people.split_once('>').unwrap().1;
   assert!(
      serde_json::from_str::<Value>(people)
         .unwrap()
         .as_object()
         .unwrap()
         .len()
         > 3
   );
   assert!(!body.contains("<script"));
   assert!(!body.contains("<img src=x"));
   let at = body.find("=\"javascript:");
   assert!(
      at.is_none(),
      "{:.200}",
      &body[at.unwrap_or(0).saturating_sub(80)..]
   );
   for part in body.split('<') {
      let tag = part.split('>').next().unwrap_or_default();
      // Quoted values may say anything, the names around them may not.
      let names: String = tag.split('"').step_by(2).collect();
      assert!(!names.contains("onerror"), "{tag}");
   }
}

#[test]
fn a_dry_run_lists_the_files() {
   let sample = Sample::load();
   let wanted = Wanted::default();
   let _ = whole(&sample, Lang::En, &wanted, 100);
   let wants = wanted.take();
   let of = |kind| wants.iter().filter(|want| want.kind == kind).count();
   assert!(of(Kind::Avatar) >= 6);
   assert!(of(Kind::Emoji) >= 8);
   assert!(
      wants
         .iter()
         .any(|want| want.kind == Kind::File && want.name == "report.pdf")
   );
   assert!(wants.iter().any(|want| want.kind == Kind::Video));
   assert!(wants.iter().any(|want| want.kind == Kind::Audio));
}

#[test]
fn groups_follow_discords_rules() {
   let message = |id: &str, author: &str, minute: u32| -> Message {
      serde_json::from_value(serde_json::json!({
          "id": id, "author": { "id": author },
          "timestamp": format!("2026-12-12T10:{minute:02}:00.000000+00:00"), "content": "x"
      }))
      .unwrap()
   };
   let groups = |messages: &[Message]| {
      let mut html = Html::new(look(Lang::En, 0));
      html
         .page(messages, &Book::default(), &Online)
         .matches("msg first")
         .count()
   };
   assert_eq!(groups(&[message("1", "a", 0), message("2", "a", 6)]), 1);
   assert_eq!(groups(&[message("1", "a", 0), message("2", "a", 7)]), 2);
   assert_eq!(groups(&[message("1", "a", 0), message("2", "b", 1)]), 2);
   let mut reply = message("2", "a", 1);
   reply.kind = 19;
   assert_eq!(groups(&[message("1", "a", 0), reply]), 2);
}

#[test]
fn a_forum_lists_its_posts() {
   let mut sample = Sample::load();
   sample.book.channel.kind = 15;
   let first = sample
      .messages
      .iter()
      .find(|message| message.attachments.len() == 1)
      .cloned();
   let posts = [
      Post {
         thread: sample.thread.clone(),
         first,
      },
      Post {
         thread: sample.thread.clone(),
         first:  None,
      },
   ];
   let mut html = Html::new(look(Lang::En, sample.now));
   let out = html.posts(&posts, &sample.book, &Online);
   balanced(&out);
   assert_eq!(out.matches("href=\"#t").count(), 2);
}

#[test]
fn the_page_says_where_it_is_from() {
   let sample = Sample::load();
   let page = whole(&sample, Lang::En, &Online, 100);
   let (guild, channel) = (sample.book.guild.as_ref().unwrap(), &sample.book.channel);
   assert!(page.contains(&format!(
      "<title>#{} | {}</title>",
      channel.name, guild.name
   )));
   assert!(page.contains("<link rel=\"icon\""));
   for id in [&guild.id, &channel.id, &sample.thread.id] {
      assert!(page.contains(&format!("<code>{id}</code>")));
   }
   let author = &sample.messages[0].author;
   assert!(page.contains(&format!("\"handle\":\"@{}\"", author.username)));
   assert!(page.contains(&format!("\"id\":\"{}\"", author.id)));
}

#[test]
fn a_direct_message_has_no_server() {
   let mut sample = Sample::load();
   sample.book.guild = None;
   sample.book.channel.kind = 1;
   sample.book.channel.name = String::new();
   sample.book.channel.recipients = vec![sample.messages[0].author.clone()];
   let page = whole(&sample, Lang::En, &Online, 100);
   assert!(page.contains("<title>@"));
   assert!(!page.contains("Server ID"));
   assert!(page.contains(&format!("<code>{}</code>", sample.messages[0].author.id)));
}

#[test]
fn a_voice_channels_chat_has_no_hash() {
   let mut sample = Sample::load();
   sample.book.channel.kind = 2;
   sample.book.channel.name = "lounge".to_owned();
   let page = whole(&sample, Lang::En, &Online, 100);
   assert!(page.contains("<title>lounge | "));
   assert!(page.contains("Welcome to lounge!"));
   assert!(page.contains("<dd>lounge</dd>") && !page.contains("<dd>#lounge</dd>"));
   assert!(page.contains("This is the start of the lounge channel."));
   assert!(page.contains(
      "<span class=\"bar-icon\"><svg class=\"i\" aria-hidden=\"true\"><use href=\"#i-chat\"/>"
   ));
}
