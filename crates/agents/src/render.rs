//! Widgets for the items of a [`Transcript`](agents_chat::Transcript).
//!
//! Each item becomes one widget, rebuilt whole when it changes: a reply is
//! a column of labels made from its Markdown blocks, a tool call a
//! collapsed row whose icon says how it went.

use adw::prelude::*;
use agents_chat::{Block, Item, ToolCall, ToolStatus, blocks};

/// The most output a tool row shows; the rest is cut.
const OUTPUT_CHARS: usize = 4000;

/// A widget for `item`.
pub fn item(item: &Item) -> gtk::Widget {
    match item {
        Item::User(text) => user(text),
        Item::Assistant { text, error } => assistant(text, error.as_deref()),
        Item::Tool(call) => tool(call),
        Item::Notice { error, text } => {
            let label = text_label(text);
            label.set_halign(gtk::Align::Center);
            label.add_css_class(if *error { "error" } else { "dim-label" });
            label.upcast()
        }
    }
}

fn text_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .xalign(0.0)
        .build()
}

fn markup_label(markup: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .xalign(0.0)
        .build();
    label.set_markup(markup);
    label
}

fn user(text: &str) -> gtk::Widget {
    let label = text_label(text);
    let bubble = gtk::Box::builder()
        .halign(gtk::Align::End)
        .margin_start(48)
        .css_classes(["card", "user-message"])
        .build();
    label.set_margin_top(9);
    label.set_margin_bottom(9);
    label.set_margin_start(12);
    label.set_margin_end(12);
    bubble.append(&label);
    bubble.update_property(&[gtk::accessible::Property::Label(&format!("You: {text}"))]);
    bubble.upcast()
}

fn assistant(text: &str, error: Option<&str>) -> gtk::Widget {
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .build();
    for block in blocks(text) {
        column.append(&block_widget(&block));
    }
    if let Some(error) = error {
        let label = text_label(error);
        label.add_css_class("error");
        column.append(&label);
    }
    column.upcast()
}

fn monospace(text: &str) -> gtk::Widget {
    let label = gtk::Label::builder()
        .label(text)
        .selectable(true)
        .xalign(0.0)
        .css_classes(["monospace"])
        .margin_top(9)
        .margin_bottom(9)
        .margin_start(12)
        .margin_end(12)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&label)
        .build();
    let frame = gtk::Frame::builder()
        .child(&scroller)
        .css_classes(["view", "code-block"])
        .build();
    frame.upcast()
}

fn block_widget(block: &Block) -> gtk::Widget {
    match block {
        Block::Paragraph(markup) => markup_label(markup).upcast(),
        Block::Heading { level, markup } => {
            let label = markup_label(markup);
            label.add_css_class(match level {
                1 => "title-2",
                2 => "title-3",
                _ => "heading",
            });
            label.upcast()
        }
        Block::ListItem {
            marker,
            depth,
            markup,
        } => {
            let row = gtk::Box::builder()
                .spacing(6)
                .margin_start(i32::try_from(*depth * 18).unwrap_or(0))
                .build();
            let marker = gtk::Label::builder()
                .label(marker)
                .valign(gtk::Align::Start)
                .xalign(1.0)
                .width_chars(2)
                .build();
            let label = markup_label(markup);
            label.set_hexpand(true);
            row.append(&marker);
            row.append(&label);
            row.upcast()
        }
        Block::Quote(markup) => {
            let label = markup_label(markup);
            label.set_margin_start(12);
            label.add_css_class("dim-label");
            label.upcast()
        }
        Block::Code { text, .. } | Block::Table(text) => monospace(text),
        Block::Rule => gtk::Separator::new(gtk::Orientation::Horizontal).upcast(),
    }
}

fn tool(call: &ToolCall) -> gtk::Widget {
    let row = adw::ExpanderRow::builder()
        .title(&call.name)
        .subtitle(call.summary())
        .use_markup(false)
        .subtitle_lines(1)
        .build();
    let (status, prefix): (&str, gtk::Widget) = match call.status {
        ToolStatus::Requested => (
            "Waiting",
            gtk::Image::from_icon_name("content-loading-symbolic").upcast(),
        ),
        ToolStatus::Running => (
            "Running",
            gtk::Spinner::builder().spinning(true).build().upcast(),
        ),
        ToolStatus::Done => (
            "Done",
            gtk::Image::from_icon_name("object-select-symbolic").upcast(),
        ),
        ToolStatus::Failed => {
            let icon = gtk::Image::from_icon_name("dialog-error-symbolic");
            icon.add_css_class("error");
            ("Failed", icon.upcast())
        }
    };
    prefix.set_tooltip_text(Some(status));
    prefix.update_property(&[gtk::accessible::Property::Label(status)]);
    row.add_prefix(&prefix);

    let mut details = serde_json::to_string_pretty(&call.args).unwrap_or_default();
    if !call.output.is_empty() {
        let output: String = call.output.chars().take(OUTPUT_CHARS).collect();
        details.push_str("\n\n");
        details.push_str(&output);
        if call.output.chars().count() > OUTPUT_CHARS {
            details.push('…');
        }
    }
    let label = gtk::Label::builder()
        .label(details.trim())
        .selectable(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::Char)
        .xalign(0.0)
        .css_classes(["monospace", "caption"])
        .margin_top(9)
        .margin_bottom(9)
        .margin_start(12)
        .margin_end(12)
        .build();
    row.add_row(&label);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.append(&row);
    list.upcast()
}
