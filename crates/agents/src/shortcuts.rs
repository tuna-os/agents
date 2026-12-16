//! The Keyboard Shortcuts window (`win.show-help-overlay`, Ctrl+?).

fn shortcut(title: &str, accelerator: &str) -> gtk::ShortcutsShortcut {
    gtk::ShortcutsShortcut::builder()
        .title(title)
        .accelerator(accelerator)
        .build()
}

/// Builds the shortcuts window.
pub fn window() -> gtk::ShortcutsWindow {
    let chat = gtk::ShortcutsGroup::builder().title("Chat").build();
    chat.add_shortcut(&shortcut("New Chat", "<Control>n"));
    chat.add_shortcut(&shortcut("Send Message", "Return"));
    chat.add_shortcut(&shortcut("New Line", "<Shift>Return"));
    chat.add_shortcut(&shortcut("Stop Reply", "Escape"));
    let general = gtk::ShortcutsGroup::builder().title("General").build();
    general.add_shortcut(&shortcut("New Window", "<Control><Shift>n"));
    general.add_shortcut(&shortcut("Preferences", "<Control>comma"));
    general.add_shortcut(&shortcut("Keyboard Shortcuts", "<Control>question"));
    general.add_shortcut(&shortcut("Close Window", "<Control>w"));
    general.add_shortcut(&shortcut("Quit", "<Control>q"));
    let section = gtk::ShortcutsSection::builder()
        .section_name("shortcuts")
        .build();
    section.add_group(&chat);
    section.add_group(&general);
    let window = gtk::ShortcutsWindow::builder().modal(true).build();
    window.add_section(&section);
    window
}
