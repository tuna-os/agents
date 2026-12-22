//! The Accounts page: model providers omp can sign in to, and the
//! credentials it holds (tuna-os/agents#1).
//!
//! The page keeps one omp process for its queries and starts another for
//! each sign-in ([`crate::login`]). After a sign-in the query process is
//! replaced, so the next listing reads the new credential from disk.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use omp_rpc::{Account, Client, Error, Provider};

use crate::{Callbacks, Toaster, login, omp};

struct Inner {
    page: adw::PreferencesPage,
    problem: adw::PreferencesGroup,
    signed_in: adw::PreferencesGroup,
    providers: adw::PreferencesGroup,
    get_omp: gtk::Button,
    search: gtk::SearchEntry,
    rows: RefCell<Vec<(adw::PreferencesGroup, gtk::Widget)>>,
    provider_rows: RefCell<Vec<(adw::ActionRow, String)>>,
    client: RefCell<Option<Client>>,
    loading: Cell<bool>,
    toaster: Toaster,
    on_change: Callbacks<[Provider]>,
}

/// The Accounts preferences page.
#[derive(Clone)]
pub struct AccountsPage {
    inner: Rc<Inner>,
}

impl std::fmt::Debug for AccountsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountsPage").finish_non_exhaustive()
    }
}

impl AccountsPage {
    /// Builds the page. It loads when first shown.
    pub fn new(toaster: Toaster) -> Self {
        let page = adw::PreferencesPage::builder()
            .title("Accounts")
            .icon_name("system-users-symbolic")
            .description(
                "Sign in to a model provider so Agents can use its models. Oh My Pi (omp) \
                 keeps the sign-in, so omp in the terminal can use it too.",
            )
            .build();
        let problem = adw::PreferencesGroup::builder().visible(false).build();
        let retry = gtk::Button::builder()
            .label("Try Again")
            .css_classes(["pill"])
            .build();
        let get_omp = gtk::Button::builder()
            .label("Get Oh My Pi")
            .tooltip_text(omp::WEBSITE)
            .css_classes(["pill", "suggested-action"])
            .build();
        get_omp.connect_clicked(omp::open_website);
        let buttons = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .halign(gtk::Align::Center)
            .build();
        buttons.append(&get_omp);
        buttons.append(&retry);
        problem.add(&buttons);
        let signed_in = adw::PreferencesGroup::builder().title("Signed In").build();
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search providers")
            .valign(gtk::Align::Center)
            .build();
        let providers = adw::PreferencesGroup::builder()
            .title("Providers")
            .header_suffix(&search)
            .build();
        page.add(&problem);
        page.add(&signed_in);
        page.add(&providers);

        let this = Self {
            inner: Rc::new(Inner {
                page,
                problem,
                signed_in,
                providers,
                get_omp,
                search,
                rows: RefCell::default(),
                provider_rows: RefCell::default(),
                client: RefCell::default(),
                loading: Cell::new(false),
                toaster,
                on_change: RefCell::default(),
            }),
        };
        let weak = Rc::downgrade(&this.inner);
        retry.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                Self { inner }.refresh();
            }
        });
        let weak = Rc::downgrade(&this.inner);
        this.inner.search.connect_search_changed(move |entry| {
            if let Some(inner) = weak.upgrade() {
                filter(&inner, &entry.text());
            }
        });
        let weak = Rc::downgrade(&this.inner);
        this.inner.page.connect_map(move |_| {
            if let Some(inner) = weak.upgrade()
                && inner.rows.borrow().is_empty()
            {
                Self { inner }.refresh();
            }
        });
        this
    }

    /// The page.
    #[must_use]
    pub fn widget(&self) -> &adw::PreferencesPage {
        &self.inner.page
    }

    /// Calls `f` with the providers after every load.
    pub fn connect_loaded(&self, f: impl Fn(&[Provider]) + 'static) {
        self.inner.on_change.borrow_mut().push(Box::new(f));
    }

    /// Reloads providers and accounts from omp.
    pub fn refresh(&self) {
        if self.inner.loading.replace(true) {
            return;
        }
        let this = self.clone();
        glib::spawn_future_local(async move {
            this.clear();
            this.show_problem(false);
            let spinner = gtk::Spinner::builder().spinning(true).build();
            let loading = adw::ActionRow::builder().title("Asking Oh My Pi…").build();
            loading.add_suffix(&spinner);
            this.add(&this.inner.signed_in, &loading);
            let result = this.load().await;
            this.clear();
            this.inner.loading.set(false);
            match result {
                Ok((providers, accounts)) => {
                    this.show_problem(false);
                    this.show(&providers, accounts);
                    for f in this.inner.on_change.borrow().iter() {
                        f(&providers);
                    }
                }
                Err(err) => {
                    this.inner.client.replace(None);
                    this.inner
                        .get_omp
                        .set_visible(matches!(err, Error::NotFound));
                    this.inner.problem.set_title(if err.is_missing_or_old() {
                        "Oh My Pi Is Needed"
                    } else {
                        "Oh My Pi Could Not Be Reached"
                    });
                    this.inner
                        .problem
                        .set_description(Some(&omp::describe(&err)));
                    this.show_problem(true);
                }
            }
        });
    }

    async fn client(&self) -> Result<Client, Error> {
        let current = self.inner.client.borrow().clone();
        if let Some(client) = current
            && client.exit_info().is_none()
        {
            return Ok(client);
        }
        let client = omp::connect().await?;
        self.inner.client.replace(Some(client.clone()));
        Ok(client)
    }

    async fn load(&self) -> Result<(Vec<Provider>, Vec<(Provider, Account)>), Error> {
        let client = self.client().await?;
        let providers = client.login_providers().await?;
        let mut accounts = Vec::new();
        for provider in providers.iter().filter(|p| p.authenticated) {
            for account in client.accounts(&provider.id).await? {
                accounts.push((provider.clone(), account));
            }
        }
        Ok((providers, accounts))
    }

    /// Shows the problem instead of the two lists, or the lists.
    fn show_problem(&self, problem: bool) {
        self.inner.problem.set_visible(problem);
        self.inner.signed_in.set_visible(!problem);
        self.inner.providers.set_visible(!problem);
    }

    fn add(&self, group: &adw::PreferencesGroup, row: &impl IsA<gtk::Widget>) {
        group.add(row);
        self.inner
            .rows
            .borrow_mut()
            .push((group.clone(), row.clone().upcast()));
    }

    fn clear(&self) {
        for (group, row) in self.inner.rows.borrow_mut().drain(..) {
            group.remove(&row);
        }
        self.inner.provider_rows.borrow_mut().clear();
    }

    fn show(&self, providers: &[Provider], accounts: Vec<(Provider, Account)>) {
        if accounts.is_empty() {
            let row = adw::ActionRow::builder()
                .title("Not signed in to any provider")
                .subtitle("Choose a provider below to sign in.")
                .build();
            self.add(&self.inner.signed_in, &row);
        }
        for (provider, account) in accounts {
            self.add(&self.inner.signed_in, &self.account_row(provider, account));
        }
        for provider in providers {
            let row = self.provider_row(provider);
            self.add(&self.inner.providers, &row);
            let key = format!("{} {}", provider.name, provider.id).to_lowercase();
            self.inner.provider_rows.borrow_mut().push((row, key));
        }
        filter(&self.inner, &self.inner.search.text());
    }

    fn account_row(&self, provider: Provider, account: Account) -> adw::ActionRow {
        let subtitle = if account.active {
            format!("{} · In use", account.label)
        } else {
            account.label.clone()
        };
        let row = adw::ActionRow::builder()
            .title(&provider.name)
            .subtitle(subtitle)
            .build();
        let sign_out = gtk::Button::builder()
            .label("Sign Out…")
            .valign(gtk::Align::Center)
            .build();
        let this = self.clone();
        sign_out.connect_clicked(move |button| this.confirm_sign_out(button, &provider, &account));
        row.add_suffix(&sign_out);
        row
    }

    fn provider_row(&self, provider: &Provider) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(&provider.name)
            .sensitive(provider.available)
            .build();
        if provider.authenticated {
            row.set_subtitle("Signed in");
        }
        if !provider.available {
            row.set_subtitle("Not available on this computer");
            return row;
        }
        let label = if provider.authenticated {
            "Add Account…"
        } else {
            "Sign In…"
        };
        let button = gtk::Button::builder()
            .label(label)
            .valign(gtk::Align::Center)
            .build();
        let this = self.clone();
        let provider = provider.clone();
        button.connect_clicked(move |button| {
            let after = this.clone();
            login::present(
                button,
                provider.clone(),
                Rc::clone(&this.inner.toaster),
                move || {
                    // A fresh process reads the new credential.
                    if let Some(client) = after.inner.client.borrow_mut().take() {
                        client.close();
                    }
                    after.refresh();
                },
            );
        });
        row.add_suffix(&button);
        row.set_activatable_widget(Some(&button));
        row
    }

    fn confirm_sign_out(&self, parent: &gtk::Button, provider: &Provider, account: &Account) {
        let dialog = adw::AlertDialog::builder()
            .heading(format!("Sign Out of {}?", provider.name))
            .body(format!(
                "Oh My Pi will forget “{}” on this computer. Agents, and omp in the terminal, \
                 will stop using it until you sign in again.",
                account.label
            ))
            .close_response("cancel")
            .default_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("sign-out", "Sign Out")]);
        dialog.set_response_appearance("sign-out", adw::ResponseAppearance::Destructive);
        let this = self.clone();
        let (provider, account) = (provider.clone(), account.clone());
        dialog.connect_response(None, move |_, response| {
            if response != "sign-out" {
                return;
            }
            let (this, provider, account) = (this.clone(), provider.clone(), account.clone());
            glib::spawn_future_local(async move {
                let result = match this.client().await {
                    Ok(client) => client.logout(&provider.id, account.credential_id).await,
                    Err(err) => Err(err),
                };
                match result {
                    Ok(done) => {
                        let message = match done.remaining_source {
                            Some(source) => format!(
                                "Signed out of {}. It is still signed in through {source}.",
                                provider.name
                            ),
                            None => format!("Signed out of {}", provider.name),
                        };
                        (this.inner.toaster)(&message);
                    }
                    Err(err) => (this.inner.toaster)(&omp::describe(&err)),
                }
                this.refresh();
            });
        });
        dialog.present(Some(parent));
    }
}

fn filter(inner: &Inner, query: &str) {
    let query = query.trim().to_lowercase();
    let mut any = false;
    for (row, key) in inner.provider_rows.borrow().iter() {
        let shown = query.is_empty() || query.split_whitespace().all(|word| key.contains(word));
        row.set_visible(shown);
        any |= shown;
    }
    inner.providers.set_description(if any || query.is_empty() {
        None
    } else {
        Some("No providers match your search.")
    });
}
