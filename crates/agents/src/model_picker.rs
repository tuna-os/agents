//! The model picker: a popover with a search field over the models, grouped
//! under their providers' names. Choosing a row activates `win.model` with
//! the model's `provider/id`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use agents_chat::model_menu;
use gtk::glib;
use omp_rpc::Model;

/// A row's facts, in the order of the list's rows.
struct Entry {
    id: String,
    name: String,
    provider: String,
    title: String,
    check: gtk::Image,
}

struct Inner {
    popover: gtk::Popover,
    search: gtk::SearchEntry,
    list: gtk::ListBox,
    stack: gtk::Stack,
    entries: RefCell<Vec<Entry>>,
    current: RefCell<String>,
}

/// The popover of the model button.
#[derive(Clone)]
pub struct ModelPicker {
    inner: Rc<Inner>,
}

impl std::fmt::Debug for ModelPicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelPicker").finish_non_exhaustive()
    }
}

impl ModelPicker {
    /// Builds an empty picker.
    pub fn new() -> Self {
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search models")
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["navigation-sidebar"])
            .build();
        let empty = adw::StatusPage::builder()
            .title("No Matching Models")
            .icon_name("edit-find-symbolic")
            .css_classes(["compact"])
            .build();
        let stack = gtk::Stack::new();
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(420)
            .build();
        stack.add_named(&scroll, Some("list"));
        stack.add_named(&empty, Some("empty"));
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .width_request(280)
            .build();
        content.append(&search);
        content.append(&stack);
        let popover = gtk::Popover::builder().child(&content).build();
        let this = Self {
            inner: Rc::new(Inner {
                popover,
                search,
                list,
                stack,
                entries: RefCell::default(),
                current: RefCell::default(),
            }),
        };
        this.connect();
        this
    }

    /// The popover, for `gtk::MenuButton::set_popover`.
    pub fn popover(&self) -> &gtk::Popover {
        &self.inner.popover
    }

    fn connect(&self) {
        let inner = &self.inner;

        let weak = Rc::downgrade(inner);
        inner.list.set_filter_func(move |row| {
            let Some(inner) = weak.upgrade() else {
                return true;
            };
            let query = inner.search.text();
            inner
                .entries
                .borrow()
                .get(usize::try_from(row.index()).unwrap_or(usize::MAX))
                .is_none_or(|e| model_menu::matches(&query, &e.name, &e.id, &e.title))
        });

        let weak = Rc::downgrade(inner);
        inner.list.set_header_func(move |row, before| {
            let Some(inner) = weak.upgrade() else { return };
            let entries = inner.entries.borrow();
            let index = |r: &gtk::ListBoxRow| usize::try_from(r.index()).ok();
            let Some(entry) = index(row).and_then(|i| entries.get(i)) else {
                return;
            };
            let same = before
                .and_then(index)
                .and_then(|i| entries.get(i))
                .is_some_and(|b| b.provider == entry.provider);
            if same {
                row.set_header(None::<&gtk::Widget>);
            } else {
                let title = gtk::Label::builder()
                    .label(&entry.title)
                    .xalign(0.0)
                    .wrap(true)
                    .css_classes(["heading"])
                    .margin_top(6)
                    .margin_bottom(4)
                    .margin_start(6)
                    .build();
                row.set_header(Some(&title));
            }
        });

        let weak = Rc::downgrade(inner);
        inner.search.connect_search_changed(move |_| {
            if let Some(inner) = weak.upgrade() {
                Self { inner }.refilter();
            }
        });

        // Enter in the search field picks the first match.
        let weak = Rc::downgrade(inner);
        inner.search.connect_activate(move |_| {
            if let Some(inner) = weak.upgrade()
                && let Some(row) = first_visible(&inner.list)
            {
                row.activate();
            }
        });

        // Down from the search field goes to the first match.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(inner);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Down
                && let Some(inner) = weak.upgrade()
                && let Some(row) = first_visible(&inner.list)
            {
                row.grab_focus();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        inner.search.add_controller(keys);

        let weak = Rc::downgrade(inner);
        inner.list.connect_row_activated(move |list, row| {
            let Some(inner) = weak.upgrade() else { return };
            let id = usize::try_from(row.index())
                .ok()
                .and_then(|i| inner.entries.borrow().get(i).map(|e| e.id.clone()));
            if let Some(id) = id {
                inner.popover.popdown();
                // Through the window's action, as a menu item would.
                let _ = list.activate_action("win.model", Some(&id.to_variant()));
            }
        });

        // A fresh search each time it opens, with the typing in the field.
        let weak = Rc::downgrade(inner);
        inner.popover.connect_show(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.search.set_text("");
                inner.search.grab_focus();
            }
        });
    }

    fn refilter(&self) {
        self.inner.list.invalidate_filter();
        self.inner.list.invalidate_headers();
        let any = first_visible(&self.inner.list).is_some();
        self.inner
            .stack
            .set_visible_child_name(if any { "list" } else { "empty" });
    }

    /// Replaces the models. `names` maps provider ids to the names Accounts
    /// shows; `models` arrive grouped by provider, as omp lists them.
    pub fn set_models(&self, models: &[Model], names: &HashMap<String, String>) {
        let inner = &self.inner;
        while let Some(row) = inner.list.row_at_index(0) {
            inner.list.remove(&row);
        }
        let mut entries = Vec::with_capacity(models.len());
        for model in models {
            let name = model.name.clone().unwrap_or_else(|| model.id.clone());
            let check = gtk::Image::from_icon_name("object-select-symbolic");
            check.set_visible(false);
            let label = gtk::Label::builder()
                .label(&name)
                .xalign(0.0)
                .hexpand(true)
                .wrap(true)
                .build();
            let row = gtk::Box::builder().spacing(12).build();
            row.append(&label);
            row.append(&check);
            let list_row = gtk::ListBoxRow::new();
            list_row.set_child(Some(&row));
            inner.list.append(&list_row);
            entries.push(Entry {
                id: model.qualified_id(),
                name,
                provider: model.provider.clone(),
                title: model_menu::provider_title(&model.provider, names),
                check,
            });
        }
        inner.entries.replace(entries);
        self.mark_current();
        self.refilter();
    }

    /// Marks the model in use, by its `provider/id`.
    pub fn set_current(&self, id: &str) {
        self.inner.current.replace(id.to_owned());
        self.mark_current();
    }

    fn mark_current(&self) {
        let current = self.inner.current.borrow();
        for entry in self.inner.entries.borrow().iter() {
            entry.check.set_visible(entry.id == *current);
        }
    }
}

/// The first row the filter lets through.
fn first_visible(list: &gtk::ListBox) -> Option<gtk::ListBoxRow> {
    let mut i = 0;
    while let Some(row) = list.row_at_index(i) {
        if row.is_child_visible() {
            return Some(row);
        }
        i += 1;
    }
    None
}
