//! The default agent: which coding agent the desktop opens when asked for
//! help (tuna-os/agents#2).
//!
//! The choice is written to Tuna Desktop's `org.tuna.shell default-agent`
//! when the host has that key (Tuna's shell, crash handler and Compass read
//! it), else to this app's own `org.tunaos.Agents default-agent`. Tuna's key
//! is read and written with `gsettings` on the host: inside the Flatpak,
//! GSettings would otherwise see only the sandbox's schemas. The rules
//! (which ids, which backend) are `agents_registry`'s.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use agents_host::{HostRunner, parse_gvariant_string};
use agents_registry::{
    Agent, Availability, Backend, DEFAULT_AGENT_KEY, Kind, OWN_SCHEMA, Selection, Status,
    TUNA_SCHEMA, cli_programs, value_to_write,
};
use gtk::{gio, glib};

use crate::{Callbacks, Toaster};

/// Where the default agent is kept, and access to it.
#[derive(Clone)]
pub struct DefaultAgentStore {
    backend: Backend,
    own: Option<gio::Settings>,
    host: HostRunner,
}

impl std::fmt::Debug for DefaultAgentStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DefaultAgentStore")
            .field("backend", &self.backend)
            .finish_non_exhaustive()
    }
}

fn own_settings() -> Option<gio::Settings> {
    gio::SettingsSchemaSource::default()?.lookup(OWN_SCHEMA, true)?;
    Some(gio::Settings::new(OWN_SCHEMA))
}

impl DefaultAgentStore {
    /// Finds out where the setting lives. Asks the host, off the main loop.
    pub async fn open() -> Self {
        let host = HostRunner::detect();
        let tuna =
            gio::spawn_blocking(move || host.has_gsettings_key(TUNA_SCHEMA, DEFAULT_AGENT_KEY))
                .await
                .unwrap_or(false);
        Self {
            backend: Backend::resolve(tuna),
            own: own_settings(),
            host,
        }
    }

    /// Where the setting is written.
    #[must_use]
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// The current choice.
    pub async fn get(&self) -> Selection {
        match self.backend {
            Backend::Tuna => {
                let host = self.host;
                let raw =
                    gio::spawn_blocking(move || host.gsettings_get(TUNA_SCHEMA, DEFAULT_AGENT_KEY))
                        .await
                        .ok()
                        .flatten()
                        .and_then(|text| parse_gvariant_string(&text))
                        .unwrap_or_default();
                Selection::parse(&raw)
            }
            Backend::Own => self.own.as_ref().map_or(Selection::None, |settings| {
                Selection::parse(&settings.string(DEFAULT_AGENT_KEY))
            }),
        }
    }

    /// Stores a choice: a registry id, or `""` for none.
    pub async fn set(&self, id: &str) -> Result<(), String> {
        let value = value_to_write(id).map_err(|err| err.to_string())?;
        match self.backend {
            Backend::Tuna => {
                let host = self.host;
                gio::spawn_blocking(move || {
                    host.gsettings_set_string(TUNA_SCHEMA, DEFAULT_AGENT_KEY, value)
                })
                .await
                .map_err(|_| "The setting could not be saved.".to_owned())?
                .map_err(|err| format!("The setting could not be saved: {err}"))
            }
            Backend::Own => {
                let settings = self
                    .own
                    .as_ref()
                    .ok_or_else(|| format!("The {OWN_SCHEMA} settings schema is not installed."))?;
                settings
                    .set_string(DEFAULT_AGENT_KEY, value)
                    .map_err(|err| format!("The setting could not be saved: {err}"))
            }
        }
    }
}

/// What is installed on the host, gathered off the main loop.
pub async fn availability() -> Availability {
    let host = HostRunner::detect();
    gio::spawn_blocking(move || Availability {
        flatpaks: host.installed_flatpaks().unwrap_or_default(),
        programs: host.find_programs(&cli_programs()).unwrap_or_default(),
    })
    .await
    .unwrap_or_default()
}

/// Opens the software centre at an app.
pub fn open_uri(widget: &impl IsA<gtk::Widget>, uri: &str, toaster: Toaster) {
    let window = widget.root().and_downcast::<gtk::Window>();
    gtk::UriLauncher::new(uri).launch(window.as_ref(), gio::Cancellable::NONE, move |result| {
        if let Err(err) = result {
            tracing::warn!(%err, "could not open a link");
            toaster("The link could not be opened.");
        }
    });
}

/// The choice itself: one radio row per agent, in three groups (desktop
/// apps, command-line agents, none). Shared by [`DefaultAgentPage`] and
/// the setup widget.
pub struct AgentChooser {
    groups: Vec<adw::PreferencesGroup>,
    apps: adw::PreferencesGroup,
    clis: adw::PreferencesGroup,
    none: adw::PreferencesGroup,
    selected: Rc<RefCell<Selection>>,
    on_change: Rc<Callbacks<Selection>>,
}

impl std::fmt::Debug for AgentChooser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentChooser")
            .field("selected", &self.selected.borrow())
            .finish_non_exhaustive()
    }
}

impl AgentChooser {
    /// Builds the groups and starts loading what is installed and what is
    /// chosen.
    pub fn new(toaster: Toaster) -> Rc<Self> {
        let apps = adw::PreferencesGroup::builder()
            .title("Desktop Apps")
            .description(
                "Apps from FlatPark. One that is not installed can be installed from Software.",
            )
            .build();
        let clis = adw::PreferencesGroup::builder()
            .title("Command-Line Agents")
            .description("Agents installed on this computer, run in the terminal.")
            .build();
        let none = adw::PreferencesGroup::new();
        let loading = adw::ActionRow::builder()
            .title("Looking for agents…")
            .build();
        loading.add_suffix(&gtk::Spinner::builder().spinning(true).build());
        apps.add(&loading);
        let chooser = Rc::new(Self {
            groups: vec![apps.clone(), clis.clone(), none.clone()],
            apps,
            clis,
            none,
            selected: Rc::new(RefCell::new(Selection::None)),
            on_change: Rc::default(),
        });
        let this = Rc::clone(&chooser);
        glib::spawn_future_local(async move {
            let (store, available) = (DefaultAgentStore::open().await, availability().await);
            let selection = store.get().await;
            this.apps.remove(&loading);
            this.fill(&store, &available, &selection, &toaster);
        });
        chooser
    }

    /// The groups, to add to a page.
    #[must_use]
    pub fn groups(&self) -> &[adw::PreferencesGroup] {
        &self.groups
    }

    /// Calls `f` with the stored choice once it is loaded, then with each
    /// new choice once it is saved.
    pub fn connect_changed(&self, f: impl Fn(&Selection) + 'static) {
        self.on_change.borrow_mut().push(Box::new(f));
    }

    fn fill(
        &self,
        store: &DefaultAgentStore,
        available: &Availability,
        selection: &Selection,
        toaster: &Toaster,
    ) {
        *self.selected.borrow_mut() = selection.clone();
        let filling = Rc::new(Cell::new(true));
        let group_leader = gtk::CheckButton::new();
        let choose = {
            let (store, toaster, filling) =
                (store.clone(), Rc::clone(toaster), Rc::clone(&filling));
            let (selected, on_change) = (Rc::clone(&self.selected), Rc::clone(&self.on_change));
            Rc::new(move |id: &'static str| {
                if filling.get() {
                    return;
                }
                let (store, toaster) = (store.clone(), Rc::clone(&toaster));
                let (selected, on_change) = (Rc::clone(&selected), Rc::clone(&on_change));
                glib::spawn_future_local(async move {
                    match store.set(id).await {
                        Ok(()) => {
                            let selection = Selection::parse(id);
                            *selected.borrow_mut() = selection.clone();
                            for f in on_change.borrow().iter() {
                                f(&selection);
                            }
                        }
                        Err(message) => toaster(&message),
                    }
                });
            })
        };

        let mut any_cli = false;
        for (agent, status) in available.choices() {
            let row = agent_row(agent, &status, toaster);
            let check = gtk::CheckButton::builder()
                .group(&group_leader)
                .valign(gtk::Align::Center)
                .sensitive(status == Status::Installed)
                .active(matches!(selection, Selection::Agent(chosen) if chosen.id == agent.id))
                .build();
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            let choose = Rc::clone(&choose);
            let id = agent.id;
            check.connect_toggled(move |check| {
                if check.is_active() {
                    choose(id);
                }
            });
            match agent.kind {
                Kind::App { .. } => self.apps.add(&row),
                Kind::Cli { .. } => {
                    any_cli = true;
                    self.clis.add(&row);
                }
            }
        }
        if !any_cli {
            self.clis.add(
                &adw::ActionRow::builder()
                    .title("No command-line agents were found")
                    .subtitle("Agents such as omp, claude or codex appear here once installed.")
                    .build(),
            );
        }

        let none = adw::ActionRow::builder()
            .title("None")
            .subtitle("Every agent feature stays off")
            .build();
        let check = gtk::CheckButton::builder()
            .group(&group_leader)
            .valign(gtk::Align::Center)
            .active(*selection == Selection::None)
            .build();
        none.add_prefix(&check);
        none.set_activatable_widget(Some(&check));
        check.connect_toggled(move |check| {
            if check.is_active() {
                choose("");
            }
        });
        self.none.add(&none);
        if let Selection::Unknown(id) = selection {
            self.none.set_description(Some(&format!(
                "The current choice, “{id}”, is not known to this version of Agents."
            )));
        }
        filling.set(false);
        for f in self.on_change.borrow().iter() {
            f(selection);
        }
    }
}

fn agent_row(agent: &'static Agent, status: &Status, toaster: &Toaster) -> adw::ActionRow {
    let subtitle = match (agent.kind, status) {
        (Kind::App { .. }, _) if agent.is_recommended() => {
            "Recommended · TunaOS’s assistant, built on Oh My Pi".to_owned()
        }
        (Kind::App { .. }, Status::Installed) => "Installed".to_owned(),
        (Kind::App { .. }, _) => "Not installed".to_owned(),
        (Kind::Cli { program }, _) => format!("Runs “{program}” in the terminal"),
    };
    let row = adw::ActionRow::builder()
        .title(agent.name)
        .subtitle(subtitle)
        .build();
    if *status == Status::NotInstalled
        && let Some(uri) = agent.install_uri()
    {
        let install = gtk::Button::builder()
            .label("Install")
            .valign(gtk::Align::Center)
            .tooltip_text(format!("Open {} in Software", agent.name))
            .build();
        let toaster = Rc::clone(toaster);
        install.connect_clicked(move |button| open_uri(button, &uri, Rc::clone(&toaster)));
        row.add_suffix(&install);
    }
    row
}

/// The Default Agent preferences page.
#[derive(Debug)]
pub struct DefaultAgentPage {
    page: adw::PreferencesPage,
    _chooser: Rc<AgentChooser>,
}

impl DefaultAgentPage {
    /// Builds the page.
    pub fn new(toaster: Toaster) -> Self {
        let page = adw::PreferencesPage::builder()
            .title("Default Agent")
            .icon_name("starred-symbolic")
            .description(
                "The default agent answers when you ask the desktop for help, for example \
                 after an app crashes. With None, every agent feature stays off.",
            )
            .build();
        let chooser = AgentChooser::new(toaster);
        for group in chooser.groups() {
            page.add(group);
        }
        Self {
            page,
            _chooser: chooser,
        }
    }

    /// The page.
    #[must_use]
    pub fn widget(&self) -> &adw::PreferencesPage {
        &self.page
    }
}
