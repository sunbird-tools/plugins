use super::*;

const ID: &str = "123456789012345678";

fn full(text: &str) -> Vec<Node> {
   parse(text, Style::Full)
}

fn t(text: &str) -> Node {
   Node::Text(text.to_owned())
}

fn block(lang: &str, code: &str) -> Node {
   Node::Block {
      lang: lang.to_owned(),
      code: code.to_owned(),
   }
}

fn link(url: &str, text: &str) -> Node {
   Node::Link {
      url:   url.to_owned(),
      title: None,
      text:  vec![t(text)],
   }
}

#[test]
fn styles_nest() {
   let both = Node::Italic(vec![t("both")]);
   assert_eq!(full("**bold *both* bold**"), [Node::Bold(vec![
      t("bold "),
      both,
      t(" bold")
   ])]);
   assert_eq!(full("***both***"), [Node::Italic(vec![Node::Bold(vec![
      t("both")
   ])])]);
   assert_eq!(full("***a** b*"), [Node::Italic(vec![
      Node::Bold(vec![t("a")]),
      t(" b")
   ])]);
   assert_eq!(full("**a *b***"), [Node::Bold(vec![
      t("a "),
      Node::Italic(vec![t("b")])
   ])]);
   assert_eq!(full("__u__"), [Node::Underline(vec![t("u")])]);
   assert_eq!(full("~~s~~"), [Node::Strike(vec![t("s")])]);
   assert_eq!(full("_i_"), [Node::Italic(vec![t("i")])]);
   assert_eq!(full("||a **b**||"), [Node::Spoiler(vec![
      t("a "),
      Node::Bold(vec![t("b")])
   ])]);
   assert_eq!(full("**a `**` b**"), [Node::Bold(vec![
      t("a "),
      Node::Code("**".into()),
      t(" b")
   ])]);
}

#[test]
fn marks_without_a_partner_stay_text() {
   for text in [
      "2 * 3 * 4",
      "snake_case_name",
      "**open",
      "a_b_",
      "``",
      "||",
      "~~",
      "* ",
      "_",
   ] {
      assert_eq!(full(text), [t(text)], "{text}");
   }
   assert_eq!(full("\\*no\\*"), [t("*no*")]);
   assert_eq!(full("¯\\_(ツ)_/¯"), [t("¯_(ツ)_/¯")]);
}

#[test]
fn code_keeps_its_content() {
   assert_eq!(full("`**a**`"), [Node::Code("**a**".into())]);
   assert_eq!(full("`` `a` ``"), [Node::Code("`a`".into())]);
   assert_eq!(full("```rs\nfn a() {}\n```"), [block("rs", "fn a() {}")]);
   assert_eq!(full("```one line```"), [block("", "one line")]);
   assert_eq!(full("```\n  in\n\nout\n```\nafter"), [
      block("", "  in\n\nout"),
      t("after")
   ]);
   assert_eq!(full("a ```b``` c"), [t("a "), block("", "b"), t(" c")]);
}

#[test]
fn blocks_need_a_line_start() {
   assert_eq!(full("# Big\ntext"), [
      Node::Heading(1, vec![t("Big")]),
      t("text")
   ]);
   assert_eq!(full("a # b"), [t("a # b")]);
   assert_eq!(full("#tag"), [t("#tag")]);
   assert_eq!(full("#### four"), [t("#### four")]);
   assert_eq!(full("-# small"), [Node::Small(vec![t("small")])]);
   assert_eq!(full("a\n> b\n> c\nd"), [
      t("a\n"),
      Node::Quote(vec![t("b\nc")]),
      t("d")
   ]);
   assert_eq!(full(">>> a\nb"), [Node::Quote(vec![t("a\nb")])]);
   assert_eq!(full(">no"), [t(">no")]);
   assert_eq!(parse("# a", Style::Inline), [t("# a")]);
}

#[test]
fn lists_nest_by_indent() {
   let nested = Node::List {
      start: None,
      items: vec![vec![t("b")]],
   };
   let items = vec![vec![t("a\n"), nested], vec![t("c")]];
   assert_eq!(full("- a\n  - b\n- c"), [Node::List { start: None, items }]);
   let items = vec![vec![t("x")], vec![t("y")]];
   assert_eq!(full("3. x\n4. y\nend"), [
      Node::List {
         start: Some(3),
         items
      },
      t("end")
   ]);
}

#[test]
fn mentions_and_emoji() {
   assert_eq!(full(&format!("<@{ID}>")), [Node::User(ID.into())]);
   assert_eq!(full(&format!("<@!{ID}>")), [Node::User(ID.into())]);
   assert_eq!(full(&format!("<@&{ID}>")), [Node::Role(ID.into())]);
   assert_eq!(full(&format!("<#{ID}>")), [Node::Channel(ID.into())]);
   assert_eq!(full(&format!("</a b:{ID}>")), [Node::Command {
      name: "a b".into(),
   }]);
   assert_eq!(full("<t:1700000000:R>"), [Node::Time {
      secs:  1_700_000_000,
      style: 'R',
   }]);
   assert_eq!(full("<t:1700000000>"), [Node::Time {
      secs:  1_700_000_000,
      style: 'f',
   }]);
   let emoji = Node::Emoji {
      name:     "hi".into(),
      id:       ID.into(),
      animated: true,
   };
   assert_eq!(full(&format!("<a:hi:{ID}>")), [emoji]);
   assert_eq!(full("<@12>"), [t("<@12>")]);
   assert_eq!(full("@everyone"), [Node::Everyone]);
   let drawn = ["👨‍👩‍👧", "🇩🇪", "👍🏽", "❤️", "🏴󠁧󠁢󠁥󠁮󠁧󠁿"].map(|emoji| Node::Unicode(emoji.into()));
   assert_eq!(full("👨‍👩‍👧🇩🇪👍🏽❤️🏴󠁧󠁢󠁥󠁮󠁧󠁿"), drawn);
   assert_eq!(full("© ™ → 5"), [t("© ™ → 5")]);
   assert!(jumbo(&full(&format!("👍 <:a:{ID}>"))));
   assert!(!jumbo(&full("👍 ok")));
}

#[test]
fn links() {
   assert_eq!(full("[hi](https://a.b/c_(d))"), [link(
      "https://a.b/c_(d)",
      "hi"
   )]);
   assert_eq!(full("https://a.b/c."), [
      link("https://a.b/c", "https://a.b/c"),
      t(".")
   ]);
   assert_eq!(full("(https://a.b)"), [
      t("("),
      link("https://a.b", "https://a.b"),
      t(")")
   ]);
   assert_eq!(full("<https://a.b>"), [link("https://a.b", "https://a.b")]);
   assert_eq!(full("https://a.b/x_y_z"), [link(
      "https://a.b/x_y_z",
      "https://a.b/x_y_z"
   )]);
   assert_eq!(full("||https://a.b||"), [Node::Spoiler(vec![link(
      "https://a.b",
      "https://a.b"
   )])]);
   for bad in [
      "[x](javascript:alert(1))",
      "<javascript:alert(1)>",
      "[ ](https://a.b)",
   ] {
      assert!(
         !full(bad)
            .iter()
            .any(|node| matches!(node, Node::Link { url, .. } if !url.starts_with("https")))
      );
   }
   let jump = Node::Jump {
      channel: ID.into(),
      message: Some(ID.into()),
   };
   assert_eq!(
      full(&format!("https://discord.com/channels/@me/{ID}/{ID}")),
      [jump]
   );
}

#[test]
fn hostile_text_ends() {
   for piece in ["> ", "**", "[", "||a", "**`", "`a``", "- ", "<", "*_"] {
      full(&piece.repeat(4_000 / piece.len()));
   }
   for text in [
      "\\",
      "*\\",
      "ä**ö__ü`ß",
      "**\\é**",
      "[é](https://é)",
      "* é\\",
      "```\n```",
   ] {
      full(text);
   }
}
