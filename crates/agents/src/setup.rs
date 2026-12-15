//! The default agent and provider sign-in on one page, for first-run setup.
//!
//! `agents --setup` opens it in a window of its own, so the Initial Setup
//! page (tuna-os/ohio) can hand over to it, or mirror its layout: the same
//! choice as [`crate::DefaultAgentPage`], then, when the choice is Agents or
//! omp, a sign-in to a model provider.

use std::rc::Rc;

use adw::prelude::*;
use agents_registry::{AGENTS_ID, Selection};
use gtk::glib;

use crate::default_agent::AgentChooser;
use crate::{AccountsPage, Toaster, omp};

/// The setup widget: a default-agent choice, then sign-in.
#[derive(Debug)]
pub struct SetupWidget {
    page: adw::PreferencesPage,
    _chooser: Rc<AgentChooser>,
}

/// Whether a choice needs a model provider signed in through omp.
fn needs_sign_in(selection: &Selection) -> bool {
    matches!(selection, Selection::Agent(agent) if agent.id == AGENTS_ID || agent.id == "omp")
}

impl SetupWidget {
    /// Builds it.
    pub fn new(toaster: Toaster) -> Self {
        let page = adw::PreferencesPage::builder()
            .title("Set Up Agents")
            .description(
                "Choose the agent the desktop opens when you ask for help. Nothing is \
                 switched on until you choose one.",
            )
            .build();
        let chooser = AgentChooser::new(Rc::clone(&toaster));
        for group in chooser.groups() {
            page.add(group);
        }

        let sign_in = adw::PreferencesGroup::builder()
            .title("Model Provider")
            .description("Agents and Oh My Pi need a model provider to answer.")
            .visible(false)
            .build();
        let status = adw::ActionRow::builder().title("Checking sign-in…").build();
        let button = gtk::Button::builder()
            .label("Sign In…")
            .valign(gtk::Align::Center)
            .css_classes(["suggested-action"])
            .build();
        status.add_suffix(&button);
        sign_in.add(&status);
        page.add(&sign_in);

        let check = {
            let status = status.clone();
            move || {
                let status = status.clone();
                glib::spawn_future_local(async move {
                    let text = match omp::connect().await {
                        Ok(client) => match client.login_providers().await {
                            Ok(providers) => {
                                let signed_in: Vec<_> = providers
                                    .iter()
                                    .filter(|p| p.authenticated)
                                    .map(|p| p.name.as_str())
                                    .collect();
                                match signed_in.as_slice() {
                                    [] => "Not signed in yet".to_owned(),
                                    [one] => format!("Signed in to {one}"),
                                    many => format!("Signed in to {} providers", many.len()),
                                }
                            }
                            Err(err) => omp::describe(&err),
                        },
                        Err(err) => omp::describe(&err),
                    };
                    status.set_title(&text);
                });
            }
        };
        let check = Rc::new(check);

        let shown = {
            let (sign_in, check) = (sign_in.clone(), Rc::clone(&check));
            move |selection: &Selection| {
                let needed = needs_sign_in(selection);
                if needed && !sign_in.is_visible() {
                    check();
                }
                sign_in.set_visible(needed);
            }
        };
        chooser.connect_changed(shown);

        button.connect_clicked(move |button| {
            let dialog = adw::PreferencesDialog::new();
            let toast_target = dialog.clone();
            let toaster: Toaster = Rc::new(move |message: &str| {
                toast_target.add_toast(adw::Toast::new(message));
            });
            let accounts = AccountsPage::new(toaster);
            dialog.add(accounts.widget());
            let check = Rc::clone(&check);
            dialog.connect_closed(move |_| check());
            dialog.present(Some(button));
        });

        Self {
            page,
            _chooser: chooser,
        }
    }

    /// The widget.
    #[must_use]
    pub fn widget(&self) -> &adw::PreferencesPage {
        &self.page
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agents_registry::find;

    #[test]
    fn sign_in_follows_the_omp_based_choices() {
        assert!(needs_sign_in(&Selection::Agent(find("agents").unwrap())));
        assert!(needs_sign_in(&Selection::Agent(find("omp").unwrap())));
        assert!(!needs_sign_in(&Selection::Agent(find("claude").unwrap())));
        assert!(!needs_sign_in(&Selection::None));
    }
}
