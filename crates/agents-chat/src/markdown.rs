//! Markdown into blocks a GTK label can show.
//!
//! Assistant replies are Markdown. [`blocks`] turns one into a list of
//! [`Block`]s: paragraphs, headings, list items and quotes carry Pango
//! markup (`<b>`, `<i>`, `<s>`, `<tt>`, `<a href>`), with every piece of
//! text escaped, so the markup is always valid; code blocks and tables carry
//! plain text for a monospace label. Raw HTML is shown as text. Replies are
//! re-parsed whole as they stream: half a code fence is simply a code block
//! that is still growing.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// One block of a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// A paragraph, in Pango markup.
    Paragraph(String),
    /// A heading, level 1 to 6, in Pango markup.
    Heading {
        /// 1 to 6.
        level: u8,
        /// The text, in Pango markup.
        markup: String,
    },
    /// A list item, in Pango markup.
    ListItem {
        /// `•`, or the item's number followed by a period.
        marker: String,
        /// 0 for a top-level list, 1 for a list inside it, ….
        depth: usize,
        /// The item's text, in Pango markup; paragraphs within it are
        /// separated by blank lines.
        markup: String,
    },
    /// A block quote's paragraph, in Pango markup.
    Quote(String),
    /// A code block, plain text.
    Code {
        /// The fence's language, if it names one.
        language: Option<String>,
        /// The code, without its final newline.
        text: String,
    },
    /// A table, laid out as plain text with padded columns.
    Table(String),
    /// A thematic break.
    Rule,
}

/// Escapes text for Pango markup.
#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    /// Inline markup being collected.
    text: String,
    /// One entry per open list: the next number, or `None` for bullets.
    lists: Vec<Option<u64>>,
    /// The marker of the list item being collected, if any.
    item: Option<(String, usize)>,
    quote: usize,
    heading: Option<u8>,
    code: Option<(Option<String>, String)>,
    table: Option<Vec<Vec<String>>>,
}

impl Builder {
    fn push_text(&mut self, text: &str) {
        if let Some((_, code)) = &mut self.code {
            code.push_str(text);
        } else if let Some(rows) = &mut self.table {
            if let Some(cell) = rows.last_mut().and_then(|row| row.last_mut()) {
                cell.push_str(text);
            }
        } else {
            self.text.push_str(&escape(text));
        }
    }

    fn push_markup(&mut self, markup: &str) {
        if self.code.is_none() && self.table.is_none() {
            self.text.push_str(markup);
        }
    }

    /// Ends a paragraph-like run of inline text.
    fn flush(&mut self) {
        if self.item.is_some() {
            // Paragraphs inside a list item stay in the item.
            if !self.text.ends_with("\n\n") && !self.text.is_empty() {
                self.text.push_str("\n\n");
            }
            return;
        }
        let markup = std::mem::take(&mut self.text).trim().to_owned();
        if markup.is_empty() {
            return;
        }
        self.blocks.push(if let Some(level) = self.heading {
            Block::Heading { level, markup }
        } else if self.quote > 0 {
            Block::Quote(markup)
        } else {
            Block::Paragraph(markup)
        });
    }

    fn flush_item(&mut self) {
        if let Some((marker, depth)) = self.item.take() {
            let markup = std::mem::take(&mut self.text).trim().to_owned();
            self.blocks.push(Block::ListItem {
                marker,
                depth,
                markup,
            });
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(heading_level(level));
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush_item();
                self.flush();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .map(str::to_owned)
                        .filter(|lang| !lang.is_empty()),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(start) => {
                // A list inside an item ends the item's own text.
                self.flush_item();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush_item();
                let depth = self.lists.len().saturating_sub(1);
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}.");
                        *number += 1;
                        marker
                    }
                    _ => "•".to_owned(),
                };
                self.item = Some((marker, depth));
            }
            Tag::Emphasis => self.push_markup("<i>"),
            Tag::Strong => self.push_markup("<b>"),
            Tag::Strikethrough => self.push_markup("<s>"),
            Tag::Link { dest_url, .. } => {
                self.push_markup(&format!("<a href=\"{}\">", escape(&dest_url)));
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(Vec::new());
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(rows) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::TableCell => {
                if let Some(row) = self.table.as_mut().and_then(|rows| rows.last_mut()) {
                    row.push(String::new());
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    self.blocks.push(Block::Code { language, text });
                }
            }
            TagEnd::List(_) => {
                self.flush_item();
                self.lists.pop();
            }
            TagEnd::Item => self.flush_item(),
            TagEnd::Emphasis => self.push_markup("</i>"),
            TagEnd::Strong => self.push_markup("</b>"),
            TagEnd::Strikethrough => self.push_markup("</s>"),
            TagEnd::Link => self.push_markup("</a>"),
            TagEnd::Table => {
                if let Some(rows) = self.table.take() {
                    self.blocks.push(Block::Table(layout_table(&rows)));
                }
            }
            _ => {}
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.push_text(&text),
            Event::Code(code) => {
                if self.table.is_some() || self.code.is_some() {
                    self.push_text(&code);
                } else {
                    self.text.push_str(&format!("<tt>{}</tt>", escape(&code)));
                }
            }
            Event::Html(html) | Event::InlineHtml(html) => self.push_text(&html),
            Event::SoftBreak => self.push_text(" "),
            Event::HardBreak => self.push_text("\n"),
            Event::Rule => {
                self.flush();
                self.blocks.push(Block::Rule);
            }
            Event::TaskListMarker(done) => self.push_text(if done { "☑ " } else { "☐ " }),
            _ => {}
        }
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn layout_table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let mut lines = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let cells: Vec<String> = widths
            .iter()
            .enumerate()
            .map(|(column, width)| {
                let cell = row.get(column).map_or("", String::as_str);
                format!("{cell:<width$}")
            })
            .collect();
        lines.push(cells.join("  ").trim_end().to_owned());
        if index == 0 {
            let rule: Vec<String> = widths.iter().map(|width| "─".repeat(*width)).collect();
            lines.push(rule.join("  "));
        }
    }
    lines.join("\n")
}

/// Parses a reply.
#[must_use]
pub fn blocks(markdown: &str) -> Vec<Block> {
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut builder = Builder::default();
    for event in Parser::new_ext(markdown, options) {
        builder.event(event);
    }
    // A reply cut mid-stream may leave a block open.
    if let Some((language, text)) = builder.code.take() {
        builder.blocks.push(Block::Code {
            language,
            text: text.trim_end_matches('\n').to_owned(),
        });
    }
    builder.flush_item();
    builder.flush();
    builder.blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_with_inline_markup_are_escaped() {
        assert_eq!(
            blocks("Hello **bold** and *it* & `a<b>`.\n\nSecond [link](https://x.org/?a=1&b=2)."),
            [
                Block::Paragraph(
                    "Hello <b>bold</b> and <i>it</i> &amp; <tt>a&lt;b&gt;</tt>.".into()
                ),
                Block::Paragraph("Second <a href=\"https://x.org/?a=1&amp;b=2\">link</a>.".into()),
            ]
        );
    }

    #[test]
    fn code_blocks_keep_their_text() {
        assert_eq!(
            blocks("Run:\n\n```sh\necho <hi> && ls\n```\nDone."),
            [
                Block::Paragraph("Run:".into()),
                Block::Code {
                    language: Some("sh".into()),
                    text: "echo <hi> && ls".into()
                },
                Block::Paragraph("Done.".into()),
            ]
        );
    }

    #[test]
    fn an_unclosed_fence_while_streaming_is_still_code() {
        assert_eq!(
            blocks("```rust\nfn main() {"),
            [Block::Code {
                language: Some("rust".into()),
                text: "fn main() {".into()
            }]
        );
    }

    #[test]
    fn lists_nest_and_number() {
        let parsed = blocks("# Steps\n\n1. First\n2. Second\n   - inner *a*\n\n- bullet");
        assert_eq!(
            parsed,
            [
                Block::Heading {
                    level: 1,
                    markup: "Steps".into()
                },
                Block::ListItem {
                    marker: "1.".into(),
                    depth: 0,
                    markup: "First".into()
                },
                Block::ListItem {
                    marker: "2.".into(),
                    depth: 0,
                    markup: "Second".into()
                },
                Block::ListItem {
                    marker: "•".into(),
                    depth: 1,
                    markup: "inner <i>a</i>".into()
                },
                Block::ListItem {
                    marker: "•".into(),
                    depth: 0,
                    markup: "bullet".into()
                },
            ]
        );
    }

    #[test]
    fn quotes_rules_tables_and_html() {
        let parsed =
            blocks("> quoted\n\n---\n\n| a | long |\n|---|---|\n| xyz | 1 |\n\n<b>raw</b>");
        assert_eq!(parsed[0], Block::Quote("quoted".into()));
        assert_eq!(parsed[1], Block::Rule);
        assert_eq!(
            parsed[2],
            Block::Table("a    long\n───  ────\nxyz  1".into())
        );
        assert_eq!(parsed[3], Block::Paragraph("&lt;b&gt;raw&lt;/b&gt;".into()));
    }
}
