//! omp's questions to the user, as dialogs.
//!
//! omp asks through its extension UI sub-protocol: `select` (tool approval
//! is one: "Approve", "Approve … for this session", "Deny"), `confirm`,
//! `input` and `editor`. Each becomes an `AdwAlertDialog`; closing it any
//! other way than with a button answers "cancelled", which omp reads as a
//! refusal, so nothing runs that the user did not allow. omp withdraws a
//! question it no longer needs (`cancel`): the dialog closes unanswered.
//! Fire-and-forget requests (`notify`, `open_url`) become toasts; status
//! and widget updates meant for omp's terminal UI are ignored.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use omp_rpc::{Client, UiAnswer, UiRequest};
use serde_json::Value;

/// Options that make a `select` a tool approval: omp's labels.
const DENY: &str = "Deny";

/// The open dialogs of one window, by request id.
#[derive(Default)]
pub struct Dialogs {
    open: RefCell<HashMap<String, (adw::AlertDialog, Rc<Answer>)>>,
}

impl std::fmt::Debug for Dialogs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dialogs")
            .field("open", &self.open.borrow().len())
            .finish()
    }
}

/// Answers each request at most once.
struct Answer {
    client: Client,
    id: String,
    sent: Cell<bool>,
}

impl Answer {
    fn send(&self, answer: &UiAnswer) {
        if self.sent.replace(true) {
            return;
        }
        if let Err(err) = self.client.respond(&self.id, answer) {
            tracing::warn!(%err, id = %self.id, "could not answer omp");
        }
    }
}

impl Dialogs {
    /// Shows `request` over `parent`. `toast` shows a short message.
    pub fn handle(
        self: &Rc<Self>,
        request: UiRequest,
        client: &Client,
        parent: &impl IsA<gtk::Widget>,
        toast: &dyn Fn(adw::Toast),
    ) {
        let answer = |id: &str| {
            Rc::new(Answer {
                client: client.clone(),
                id: id.to_owned(),
                sent: Cell::new(false),
            })
        };
        match request {
            UiRequest::Select { id, title, options } => {
                let reply = answer(&id);
                let dialog = select(&title, &options, Rc::clone(&reply));
                self.present(id, dialog, reply, parent);
            }
            UiRequest::Confirm { id, title, message } => {
                let reply = answer(&id);
                let dialog = confirm(&title, message.as_deref(), Rc::clone(&reply));
                self.present(id, dialog, reply, parent);
            }
            UiRequest::Input {
                id,
                title,
                placeholder,
                ..
            } => {
                let reply = answer(&id);
                let dialog = input(&title, placeholder.as_deref(), None, Rc::clone(&reply));
                self.present(id, dialog, reply, parent);
            }
            UiRequest::Other { id, method, frame } if method == "editor" => {
                let text = |key: &str| frame.get(key).and_then(Value::as_str).unwrap_or_default();
                let reply = answer(&id);
                let dialog = input(
                    text("title"),
                    None,
                    Some(text("prefill")),
                    Rc::clone(&reply),
                );
                self.present(id, dialog, reply, parent);
            }
            UiRequest::Cancel { target_id } => {
                let open = self.open.borrow_mut().remove(&target_id);
                if let Some((dialog, answer)) = open {
                    // omp has stopped waiting: close without answering.
                    answer.sent.set(true);
                    dialog.force_close();
                }
            }
            UiRequest::Notify { message, .. } if !message.trim().is_empty() => {
                toast(adw::Toast::new(&message));
            }
            UiRequest::OpenUrl { url, .. } => {
                let link = adw::Toast::builder()
                    .title("Oh My Pi wants to open a link")
                    .button_label("Open")
                    .timeout(0)
                    .build();
                link.connect_button_clicked(move |_| {
                    gtk::UriLauncher::new(&url).launch(
                        None::<&gtk::Window>,
                        None::<&gtk::gio::Cancellable>,
                        |_| {},
                    );
                });
                toast(link);
            }
            other if other.needs_answer() => {
                // A dialog this app cannot show (`ask` and newer ones):
                // decline rather than leave omp waiting.
                if let Some(id) = other.id() {
                    answer(id).send(&UiAnswer::Cancelled);
                }
            }
            _ => {}
        }
    }

    fn present(
        self: &Rc<Self>,
        id: String,
        dialog: adw::AlertDialog,
        answer: Rc<Answer>,
        parent: &impl IsA<gtk::Widget>,
    ) {
        let weak = Rc::downgrade(self);
        let key = id.clone();
        dialog.connect_closed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.open.borrow_mut().remove(&key);
            }
        });
        self.open.borrow_mut().insert(id, (dialog.clone(), answer));
        dialog.present(Some(parent));
        focus_default(&dialog);
    }

    /// Closes every open question without an answer: omp is gone.
    pub fn close_all(&self) {
        let open: Vec<_> = self.open.borrow_mut().drain().collect();
        for (_, (dialog, answer)) in open {
            answer.sent.set(true);
            dialog.force_close();
        }
    }
}

/// Puts the keyboard focus on the default response when it is a button to
/// decline with. In a narrow window libadwaita gives the focus to the middle
/// button instead, so Enter answered a tool approval with "Approve … for this
/// session". Questions with a text field keep the focus there.
fn focus_default(dialog: &adw::AlertDialog) {
    if dialog.default_response() != Some(dialog.close_response()) {
        return;
    }
    let Some(button) = dialog.default_widget() else {
        return;
    };
    dialog.set_focus(Some(&button));
}

/// The first line as the heading and the rest as the body, unless the
/// first line is too long for a heading.
fn split(text: &str) -> (String, Option<String>) {
    let text = text.trim();
    match text.split_once('\n') {
        Some((first, rest)) if first.chars().count() <= 80 => {
            (first.trim().to_owned(), Some(rest.trim().to_owned()))
        }
        _ if text.chars().count() <= 80 => (text.to_owned(), None),
        _ => ("Oh My Pi Asks".to_owned(), Some(text.to_owned())),
    }
}

/// What a tool approval asks: omp's sentence, and below it what the tool
/// would do (a command, a path, a diff), if omp says.
fn approval_text(title: &str) -> (String, Option<String>) {
    match title.trim().split_once('\n') {
        Some((summary, details)) => (
            summary.trim().to_owned(),
            Some(details.trim_matches('\n').to_owned()),
        ),
        None => (title.trim().to_owned(), None),
    }
}

/// A command or diff, in a monospace card that scrolls when it is long.
fn code(text: &str) -> gtk::Widget {
    let label = gtk::Label::builder()
        .label(text)
        .selectable(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .xalign(0.0)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .css_classes(["monospace"])
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(240)
        .child(&label)
        .css_classes(["card"])
        .build()
        .upcast()
}

fn select(title: &str, options: &[String], answer: Rc<Answer>) -> adw::AlertDialog {
    let approval = options.iter().any(|option| option == DENY);
    let (heading, body, details) = if approval {
        let (summary, details) = approval_text(title);
        ("Allow This Action?".to_owned(), Some(summary), details)
    } else {
        let (heading, body) = split(title);
        (heading, body, None)
    };
    let dialog = adw::AlertDialog::builder().heading(&heading).build();
    if let Some(details) = details {
        dialog.set_extra_child(Some(&code(&details)));
    }
    if let Some(body) = body {
        dialog.set_body(&body);
    }
    // Response ids are option indices; "cancel" answers nothing chosen.
    if options.len() <= 4 {
        if !approval {
            dialog.add_response("cancel", "Cancel");
        }
        for (index, option) in options.iter().enumerate() {
            let response = index.to_string();
            dialog.add_response(&response, option);
            if option == DENY {
                dialog.set_close_response(&response);
                dialog.set_default_response(Some(&response));
            } else if approval && index == 0 {
                // One suggested button: omp's first option, "Approve".
                dialog.set_response_appearance(&response, adw::ResponseAppearance::Suggested);
            }
        }
        if !approval {
            dialog.set_close_response("cancel");
        }
    } else {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        for option in options {
            let row = adw::ActionRow::builder()
                .title(option)
                .use_markup(false)
                .activatable(true)
                .build();
            list.append(&row);
        }
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(360)
            .child(&list)
            .build();
        dialog.set_extra_child(Some(&scroller));
        dialog.add_response("cancel", "Cancel");
        dialog.set_close_response("cancel");
        let chosen = Rc::clone(&answer);
        let options = options.to_vec();
        let target = dialog.clone();
        list.connect_row_activated(move |_, row| {
            let index = usize::try_from(row.index()).unwrap_or(usize::MAX);
            if let Some(option) = options.get(index) {
                chosen.send(&UiAnswer::Value(option.clone()));
                target.close();
            }
        });
    }
    let labels = options.to_vec();
    dialog.connect_response(None, move |_, response| {
        match response.parse::<usize>().ok().and_then(|i| labels.get(i)) {
            Some(option) => answer.send(&UiAnswer::Value(option.clone())),
            None => answer.send(&UiAnswer::Cancelled),
        }
    });
    dialog
}

fn confirm(title: &str, message: Option<&str>, answer: Rc<Answer>) -> adw::AlertDialog {
    let (heading, body) = split(title);
    let dialog = adw::AlertDialog::builder().heading(&heading).build();
    if let Some(body) = message.map(str::to_owned).or(body) {
        dialog.set_body(&body);
    }
    dialog.add_response("no", "No");
    dialog.add_response("yes", "Yes");
    dialog.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("no");
    dialog.set_default_response(Some("no"));
    dialog.connect_response(None, move |_, response| {
        answer.send(&UiAnswer::Confirmed(response == "yes"));
    });
    dialog
}

fn input(
    title: &str,
    placeholder: Option<&str>,
    prefill: Option<&str>,
    answer: Rc<Answer>,
) -> adw::AlertDialog {
    let (heading, body) = split(title);
    let dialog = adw::AlertDialog::builder().heading(&heading).build();
    if let Some(body) = body {
        dialog.set_body(&body);
    }
    let text: Rc<dyn Fn() -> String> = if let Some(prefill) = prefill {
        let view = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(6)
            .bottom_margin(6)
            .left_margin(6)
            .right_margin(6)
            .build();
        view.buffer().set_text(prefill);
        let scroller = gtk::ScrolledWindow::builder()
            .min_content_height(160)
            .child(&view)
            .css_classes(["card"])
            .build();
        dialog.set_extra_child(Some(&scroller));
        Rc::new(move || {
            let buffer = view.buffer();
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string()
        })
    } else {
        let entry = gtk::Entry::builder()
            .placeholder_text(placeholder.unwrap_or_default())
            .activates_default(true)
            .build();
        dialog.set_extra_child(Some(&entry));
        Rc::new(move || entry.text().to_string())
    };
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("ok", "Continue");
    dialog.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("ok"));
    dialog.set_close_response("cancel");
    dialog.connect_response(None, move |_, response| {
        if response == "ok" {
            answer.send(&UiAnswer::Value(text()));
        } else {
            answer.send(&UiAnswer::Cancelled);
        }
    });
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_approval_separates_the_command_from_the_question() {
        assert_eq!(
            approval_text("bash wants to run a command:\n\nls\n  | wc -l\n"),
            (
                "bash wants to run a command:".to_owned(),
                Some("ls\n  | wc -l".to_owned())
            )
        );
        assert_eq!(
            approval_text("write wants to change a file"),
            ("write wants to change a file".to_owned(), None)
        );
    }
}
