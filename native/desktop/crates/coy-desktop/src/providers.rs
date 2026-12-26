//! Settings → Providers and the wizard's provider step (provider-panel.tsx, ProviderAccountsList.tsx,
//! custom-provider-section.tsx, OnboardingWizard.tsx `ProviderStep`): the providers of the `providerSetup` section with
//! their sign-in state and the accounts of `providerAccounts`, kept current from `account/updated` through the client's
//! section store. Sign-in, the custom provider form and the confirmations are Kit dialogs over the window.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::InputState;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, IconName, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::SectionName;
use serde_json::Value;

use crate::account::{self, SignIn, SignInPhase, SignInTarget};
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::fonts::{self, CodeText};
use crate::network;
use crate::provider_model::{
    self, AccountPool, ApiProvider, CredentialNote, CustomDraft, OAuthProvider, Protocol, ProviderPage, TestOutcome, Tone, flow_failure,
};
use crate::strings::{I18n, facts_of, listed, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, action, error_notice, fact, field, muted, notice_text, pill, status_pill, success_notice};
use crate::working_mark::WorkingMark;

/// Where the panel is shown: the Settings page, or the wizard's compact provider step.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PanelMode {
    Settings,
    Wizard,
}

/// The one API-key form open on the Settings page.
struct KeyForm {
    provider: String,
    input: Entity<InputState>,
}

pub struct ProvidersPanel {
    mode: PanelMode,
    core: Option<Core>,
    page: Option<ProviderPage>,
    pools: BTreeMap<String, AccountPool>,
    key_form: Option<KeyForm>,
    /// The wizard's key field per API-key provider.
    wizard_keys: BTreeMap<String, Entity<InputState>>,
    /// Requests in flight, by what they act on.
    working: BTreeSet<String>,
    /// The last failed request: its summary and the core's words.
    error: Option<(SharedString, Option<SharedString>)>,
    /// A refresh was asked for the setup the core published before it read the keys (`pendingSecrets`).
    settle_asked: bool,
}

impl ProvidersPanel {
    pub fn new(mode: PanelMode, core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let mut panel = ProvidersPanel {
            mode,
            core: None,
            page: None,
            pools: BTreeMap::new(),
            key_form: None,
            wizard_keys: BTreeMap::new(),
            working: BTreeSet::new(),
            error: None,
            settle_asked: false,
        };
        panel.set_core(core, cx);
        panel
    }

    /// A new connection (Retry) or none: the panel reads its sections again.
    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.working.clear();
        self.sections_changed(cx);
    }

    /// `account/updated` arrived (or the connection changed): the rows are read again from the section store.
    pub fn sections_changed(&mut self, cx: &mut Context<Self>) {
        let Some(core) = &self.core else {
            self.page = None;
            cx.notify();
            return;
        };
        self.page = core.section(SectionName::ProviderSetup, None).and_then(|setup| ProviderPage::from_setup(&setup));
        self.pools =
            core.sections(SectionName::ProviderAccounts).into_iter().filter_map(|(key, value)| Some((key, AccountPool::from_section(&value)?))).collect();
        // A setup built before the keys were read (`pendingSecrets`) is settled by one refresh, as Mixdog's panel read
        // the setup again on each push: the core publishes the full setup when asked, and only then.
        let pending = self.page.as_ref().is_some_and(|page| page.pending_secrets);
        if pending && !self.settle_asked {
            self.settle_asked = true;
            drop(core.spawn(account::refresh_provider_setup(core.client.clone(), false)));
        } else if !pending {
            self.settle_asked = false;
        }
        cx.notify();
    }

    /// Runs one account call; `done` gets its answer on the foreground. While it runs `key` is busy.
    fn run<F>(
        &mut self,
        key: String,
        call: F,
        summary: &'static str,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, &Value, &mut Context<Self>) + 'static,
    ) where
        F: Future<Output = Result<Value, mixdog_app_server_client::ClientError>> + Send + 'static,
    {
        let Some(core) = self.core.clone() else { return };
        self.working.insert(key.clone());
        self.error = None;
        let answer = core.spawn(call);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |panel, cx| {
                panel.working.remove(&key);
                match answer {
                    Some(Ok(value)) => done(panel, &value, cx),
                    Some(Err(error)) => panel.error = Some((t(cx, summary), Some(SharedString::from(account::error_text(&error))))),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn busy(&self, key: &str) -> bool {
        self.working.contains(key)
    }

    // ── API keys ──

    fn open_key_form(&mut self, provider: String, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = t(cx, "API key");
        let input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(placeholder));
        input.update(cx, |state, cx| state.focus(window, cx));
        self.key_form = Some(KeyForm { provider, input });
        cx.notify();
    }

    fn save_key(&mut self, provider: String, input: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let secret = input.read(cx).value().to_string();
        if secret.trim().is_empty() {
            return;
        }
        let Some(core) = &self.core else { return };
        let call = account::save_api_key(core.client.clone(), provider.clone(), secret);
        input.update(cx, |state, cx| state.set_value("", window, cx));
        self.run(format!("key:{provider}"), call, "Could not save the provider credentials. Try again.", cx, move |panel, _, cx| {
            if panel.key_form.as_ref().is_some_and(|form| form.provider == provider) {
                panel.key_form = None;
            }
            cx.notify();
        });
    }

    /// Forget a provider's saved key, or disconnect one OAuth account, after the person confirms.
    fn confirm_forget(&mut self, provider: String, account: Option<(String, String)>, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let (title, label) = if account.is_some() { ("Disconnect account?", "Disconnect") } else { ("Forget provider authentication?", "Forget") };
        let shown = account.as_ref().map_or(name, |(_, label)| label.clone());
        let about = t_with(cx, "Remove the saved authentication for {{name}}.", &[("name", coy_i18n::Arg::Str(&shown))]);
        let panel = cx.entity().downgrade();
        ask(Question { title: t(cx, title), about, confirm: t(cx, label), look: ButtonVariant::Danger }, window, cx, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| panel.forget(provider, account.map(|(id, _)| id), cx));
        });
    }

    fn forget(&mut self, provider: String, account: Option<String>, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let call = account::forget(core.client.clone(), provider.clone(), account);
        self.run(format!("forget:{provider}"), call, "Couldn't sign out of this provider.", cx, |_, _, _| {});
    }

    fn unlock_keyring(&mut self, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let call = account::unlock_keychain(core.client.clone());
        self.run("keychain".into(), call, "Couldn't load your setup.", cx, |_, _, _| {});
    }

    // ── sign-in ──

    fn sign_in(&mut self, provider: String, name: String, target: SignInTarget, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        SignInView::open(core, provider, name, target, window, cx);
    }

    // ── custom providers ──

    fn add_custom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let view = cx.new(|cx| CustomProviderView::new(core, window, cx));
        let title = t(cx, "Add custom provider");
        window.open_dialog(cx, move |dialog, _, _| dialog.title(title.clone()).w(px(560.)).child(view.clone()));
    }

    fn confirm_remove_custom(&mut self, provider: String, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let about = t_with(cx, "Remove {{name}} and its saved API key. Its models will no longer be available.", &[("name", coy_i18n::Arg::Str(&name))]);
        let question = Question { title: t(cx, "Delete custom provider?"), about, confirm: t(cx, "Delete"), look: ButtonVariant::Danger };
        let panel = cx.entity().downgrade();
        ask(question, window, cx, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| {
                let Some(core) = &panel.core else { return };
                let call = account::remove_custom(core.client.clone(), provider.clone());
                panel.run(format!("remove:{provider}"), call, "Could not save the custom provider.", cx, |_, _, _| {});
            });
        });
    }

    // ── the Settings page ──

    fn settings_page(&mut self, page: &ProviderPage, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut groups: Vec<AnyElement> = Vec::new();
        if let Some(issue) = page.keychain.clone() {
            let unlock = issue.can_unlock().then(|| {
                action("unlock-keyring", t(cx, "Unlock keyring"), Look::Plain, !self.busy("keychain"), app)
                    .on_click(cx.listener(|this, _, _, cx| this.unlock_keyring(cx)))
                    .into_any_element()
            });
            groups.push(
                h_flex()
                    .w_full()
                    .gap(px(12.))
                    .child(error_notice(t(cx, &issue.message), issue.path.clone().map(SharedString::from), app).flex_1())
                    .children(unlock)
                    .into_any_element(),
            );
        }
        groups.push(self.oauth_cards(page, app, cx).into_any_element());
        let api_rows: Vec<AnyElement> = {
            let count = page.api.len();
            page.api.iter().enumerate().map(|(index, provider)| self.api_row(provider, index + 1 == count, app, cx).into_any_element()).collect()
        };
        let api_rows =
            if api_rows.is_empty() { vec![div().py(px(16.)).child(muted(t(cx, "No API-key providers available."), app)).into_any_element()] } else { api_rows };
        groups.push(widgets::group(t(cx, "API-key providers"), None, api_rows, app).into_any_element());
        groups.push(self.custom_group(page, app, cx).into_any_element());
        groups
    }

    fn oauth_cards(&mut self, page: &ProviderPage, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let with_accounts: Vec<&OAuthProvider> =
            page.oauth.iter().filter(|provider| self.pools.get(&provider.id).is_some_and(|pool| !pool.accounts.is_empty())).collect();
        let without: Vec<&OAuthProvider> = page.oauth.iter().filter(|provider| !with_accounts.iter().any(|with| with.id == provider.id)).collect();
        let mut column = v_flex()
            .w_full()
            .gap(px(16.))
            .child(div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(t(cx, "OAuth providers")));
        for provider in with_accounts {
            let pool = self.pools[&provider.id].clone();
            column = column.child(self.account_card(provider, &pool, app, cx));
        }
        if !without.is_empty() {
            column = column.child(muted(t(cx, "Providers without a connected account"), app));
            let count = without.len();
            let rows: Vec<AnyElement> = without
                .into_iter()
                .enumerate()
                .map(|(index, provider)| {
                    let (id, name) = (provider.id.clone(), provider.name.clone());
                    let busy = self.busy(&format!("forget:{id}"));
                    let mut actions = vec![self.add_account_button(&id, &name, SignInTarget::First, app, cx).into_any_element()];
                    if provider.authenticated || provider.reauth_required {
                        actions.insert(0, self.forget_button(&id, &name, None, busy, app, cx).into_any_element());
                    }
                    let state = pill(
                        t(cx, provider.status_key),
                        if provider.connected {
                            Tone::Positive
                        } else if provider.reauth_required {
                            Tone::Danger
                        } else {
                            Tone::Neutral
                        },
                        app,
                    );
                    widgets::row(provider.name.clone(), vec![state.into_any_element()], None, actions, index + 1 == count, app).into_any_element()
                })
                .collect();
            column = column.child(widgets::card(rows, app));
        }
        if page.oauth.is_empty() {
            column = column.child(widgets::card(vec![div().py(px(16.)).child(muted(t(cx, "No OAuth providers available."), app)).into_any_element()], app));
        }
        column
    }

    fn account_card(&mut self, provider: &OAuthProvider, pool: &AccountPool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let count = pool.accounts.len() as i64;
        let header = h_flex()
            .w_full()
            .py(px(12.))
            .gap(px(8.))
            .border_b_1()
            .border_color(app.border_muted)
            .child(div().text_size(app.font_ui).font_weight(fonts::TITLE).text_color(app.text).child(provider.name.clone()))
            .child(muted(t_with(cx, "{{count}} accounts", &[("count", coy_i18n::Arg::Int(count))]), app))
            .child(div().flex_1())
            .child(self.add_account_button(&provider.id, &provider.name, SignInTarget::AddAccount, app, cx));
        let total = pool.accounts.len();
        let mut rows = vec![header.into_any_element()];
        for (index, account) in pool.accounts.iter().enumerate() {
            let selected = pool.is_selected(&account.id);
            let pills: Vec<AnyElement> = account
                .pills(selected)
                .into_iter()
                .map(|p| {
                    let label = match &p.name {
                        Some(name) => t_with(cx, p.key, &[("name", coy_i18n::Arg::Str(name))]),
                        None => t(cx, p.key),
                    };
                    pill(label, p.tone, app).into_any_element()
                })
                .collect();
            let meta = account.meta().into_iter().map(|meta| fact(meta.to_owned()));
            let mut actions = Vec::new();
            if !account.authenticated || account.reauth_required {
                let (id, name, account_id) = (provider.id.clone(), provider.name.clone(), account.id.clone());
                actions.push(
                    action(SharedString::from(format!("reconnect-{}-{}", provider.id, account.id)), t(cx, "Reconnect"), Look::Plain, true, app)
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.sign_in(id.clone(), name.clone(), SignInTarget::Account(account_id.clone()), window, cx)
                            }),
                        )
                        .into_any_element(),
                );
            }
            let busy = self.busy(&format!("forget:{}", provider.id));
            actions.push(self.forget_button(&provider.id, &provider.name, Some((account.id.clone(), account.label.clone())), busy, app, cx).into_any_element());
            rows.push(widgets::row_with(account.label.clone(), pills, meta, actions, index + 1 == total, app).into_any_element());
        }
        widgets::card(rows, app)
    }

    fn add_account_button(&self, id: &str, name: &str, target: SignInTarget, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let (provider, name) = (id.to_owned(), name.to_owned());
        let label = t(cx, "Add account");
        let first = target == SignInTarget::First;
        let button = if first {
            action(SharedString::from(format!("connect-{id}")), t(cx, "Connect"), Look::Plain, true, app)
        } else {
            div()
                .id(SharedString::from(format!("add-account-{id}")))
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(app.radius_md)
                .cursor_pointer()
                .text_color(app.icon_muted)
                .hover(|style| style.bg(app.hover).text_color(app.text))
                .child(Icon::new(IconName::Plus).size(px(16.)))
                .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(window, cx))
        };
        button.on_click(cx.listener(move |this, _, window, cx| this.sign_in(provider.clone(), name.clone(), target.clone(), window, cx)))
    }

    fn forget_button(&self, id: &str, name: &str, account: Option<(String, String)>, busy: bool, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let label = if account.is_some() { t(cx, "Disconnect") } else { t(cx, "Forget") };
        let element_id = SharedString::from(format!("forget-{id}-{}", account.as_ref().map_or("", |(id, _)| id.as_str())));
        let (provider, name) = (id.to_owned(), name.to_owned());
        action(element_id, label, Look::Danger, !busy, app).when(!busy, |button| {
            button.on_click(cx.listener(move |this, _, window, cx| this.confirm_forget(provider.clone(), account.clone(), name.clone(), window, cx)))
        })
    }

    fn api_row(&mut self, provider: &ApiProvider, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let id = provider.id.clone();
        let form_open = !provider.authenticated && self.key_form.as_ref().is_some_and(|form| form.provider == id);
        let meta = match &provider.note {
            None => Vec::new(),
            Some(CredentialNote::PrivateFile) => vec![fact(t(cx, "Stored in a private file"))],
            Some(CredentialNote::Environment { name }) => {
                [t(cx, "From an environment variable")].into_iter().chain(name.clone().map(SharedString::from)).map(fact).collect()
            }
        };
        let saving = self.busy(&format!("key:{id}"));
        let mut actions: Vec<AnyElement> = Vec::new();
        if !provider.authenticated && !form_open && !provider.vertex {
            let open = id.clone();
            actions.push(
                action(SharedString::from(format!("connect-{id}")), t(cx, "Connect"), Look::Plain, !saving, app)
                    .on_click(cx.listener(move |this, _, window, cx| this.open_key_form(open.clone(), window, cx)))
                    .into_any_element(),
            );
        }
        if let Some(page) = provider.key_page.clone().filter(|_| provider.authenticated || form_open) {
            let label = if provider.authenticated { SharedString::from(format!("{} ↗", t(cx, "API keys"))) } else { t(cx, "Get API key ↗") };
            actions.push(
                action(SharedString::from(format!("key-page-{id}")), label, Look::Plain, true, app)
                    .on_click(move |_, _, cx| cx.open_url(&page))
                    .into_any_element(),
            );
        }
        if form_open && let Some(form) = &self.key_form {
            let (save, cancel) = (id.clone(), id.clone());
            let input = form.input.clone();
            actions.push(div().w(px(200.)).child(field(&form.input, app)).into_any_element());
            actions.push(
                action(SharedString::from(format!("save-key-{id}")), t(cx, "Save"), Look::Primary, !saving, app)
                    .on_click(cx.listener(move |this, _, window, cx| this.save_key(save.clone(), input.clone(), window, cx)))
                    .into_any_element(),
            );
            actions.push(
                action(SharedString::from(format!("cancel-key-{id}")), t(cx, "Cancel"), Look::Plain, true, app)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.key_form.as_ref().is_some_and(|form| form.provider == cancel) {
                            this.key_form = None;
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if provider.can_forget {
            let busy = self.busy(&format!("forget:{id}"));
            actions.push(self.forget_button(&id, &provider.name, None, busy, app, cx).into_any_element());
        }
        widgets::row_with(provider.name.clone(), vec![status_pill(&provider.status, app, cx).into_any_element()], meta, actions, last, app)
    }

    fn custom_group(&mut self, page: &ProviderPage, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let add_label = t(cx, "Add custom provider");
        let add = div()
            .id("add-custom-provider")
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(app.radius_md)
            .cursor_pointer()
            .text_color(app.icon_muted)
            .hover(|style| style.bg(app.hover).text_color(app.text))
            .child(Icon::new(IconName::Plus).size(px(14.)))
            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(add_label.clone()).build(window, cx))
            .on_click(cx.listener(|this, _, window, cx| this.add_custom(window, cx)))
            .into_any_element();
        let count = page.custom.len();
        let rows: Vec<AnyElement> = if count == 0 {
            vec![div().py(px(16.)).child(muted(t(cx, "No custom providers yet."), app)).into_any_element()]
        } else {
            page.custom
                .iter()
                .enumerate()
                .map(|(index, provider)| {
                    let models = t_with(cx, "Models: {{total}}", &[("total", coy_i18n::Arg::Int(provider.models as i64))]);
                    let meta = match &provider.config_error {
                        Some(error) => vec![fact(error.clone()).gives_way()],
                        None => {
                            let protocol = fact(provider_model::protocol_label(&provider.protocol));
                            vec![protocol, fact(provider.base_url.clone()).gives_way(), fact(models)]
                        }
                    };
                    let (id, name) = (provider.id.clone(), provider.name.clone());
                    let busy = self.busy(&format!("remove:{id}"));
                    let delete = action(SharedString::from(format!("delete-{id}")), t(cx, "Delete"), Look::Danger, !busy, app)
                        .when(!busy, |button| {
                            button.on_click(cx.listener(move |this, _, window, cx| this.confirm_remove_custom(id.clone(), name.clone(), window, cx)))
                        })
                        .into_any_element();
                    widgets::row_with(
                        provider.name.clone(),
                        vec![status_pill(&provider.status, app, cx).into_any_element()],
                        meta,
                        vec![delete],
                        index + 1 == count,
                        app,
                    )
                    .into_any_element()
                })
                .collect()
        };
        widgets::group(t(cx, "Custom providers"), Some(add), rows, app)
    }

    // ── the wizard's provider step ──

    fn wizard_page(&mut self, page: &ProviderPage, app: &AppTheme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut sections = Vec::new();
        if !page.oauth.is_empty() {
            let rows: Vec<AnyElement> = page
                .oauth
                .iter()
                .map(|provider| {
                    let (id, name) = (provider.id.clone(), provider.name.clone());
                    let state = div()
                        .text_size(app.font_meta)
                        .line_height(app.line_meta)
                        .text_color(if provider.connected { app.success } else { app.text_muted })
                        .child(t(cx, provider.status_key));
                    let mut actions = Vec::new();
                    if provider.authenticated || provider.reauth_required {
                        actions.push(self.forget_button(&id, &name, None, self.busy(&format!("forget:{id}")), app, cx).into_any_element());
                    }
                    if !provider.connected {
                        actions.push(self.add_account_button(&id, &name, SignInTarget::First, app, cx).into_any_element());
                    }
                    wizard_row(&provider.name, state, actions, app).into_any_element()
                })
                .collect();
            sections.push(wizard_section(t(cx, "OAuth"), rows, app).into_any_element());
        }
        let api: Vec<ApiProvider> = page.api.iter().filter(|provider| !provider.vertex).cloned().collect();
        if !api.is_empty() {
            let rows: Vec<AnyElement> = api.iter().map(|provider| self.wizard_key_row(provider, app, window, cx).into_any_element()).collect();
            sections.push(wizard_section(t(cx, "API keys"), rows, app).into_any_element());
        }
        sections.push(
            v_flex()
                .gap(px(10.))
                .child(section_heading(t(cx, "Local models"), app))
                .child(muted(t(cx, "To add a model, ask in chat. The local-provider skill checks your PC and guides installation."), app))
                .into_any_element(),
        );
        sections
    }

    fn wizard_key_row(&mut self, provider: &ApiProvider, app: &AppTheme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let id = provider.id.clone();
        let placeholder = if provider.authenticated { t(cx, "Replace API key") } else { t(cx, "API key") };
        let input = self.wizard_keys.entry(id.clone()).or_insert_with(|| cx.new(|cx| InputState::new(window, cx).masked(true))).clone();
        input.update(cx, |state, cx| state.set_placeholder(placeholder, window, cx));
        let state_line = match &provider.detail {
            _ if provider.authenticated => vec![fact(t(cx, "Connected"))],
            // Such as the project and the place of a Google Cloud account.
            Some(detail) => facts_of(detail).into_iter().map(|detail| fact(detail.to_owned())).collect(),
            None => vec![fact(t(cx, "API key required"))],
        };
        let state = widgets::facts_in_lines(state_line).text_size(app.font_meta).line_height(app.line_meta).text_color(if provider.authenticated {
            app.success
        } else {
            app.text_muted
        });
        let saving = self.busy(&format!("key:{id}"));
        let mut actions: Vec<AnyElement> = Vec::new();
        if let Some(page) = provider.key_page.clone().filter(|_| !provider.authenticated) {
            actions.push(
                action(SharedString::from(format!("get-key-{id}")), t(cx, "Get API key ↗"), Look::Plain, true, app)
                    .on_click(move |_, _, cx| cx.open_url(&page))
                    .into_any_element(),
            );
        }
        actions.push(div().w(px(200.)).child(field(&input, app)).into_any_element());
        if provider.can_forget {
            actions.push(self.forget_button(&id, &provider.name, None, self.busy(&format!("forget:{id}")), app, cx).into_any_element());
        }
        let label = if provider.authenticated { t(cx, "Replace") } else { t(cx, "Connect") };
        let save = id.clone();
        actions.push(
            action(SharedString::from(format!("wizard-save-{id}")), label, Look::Plain, !saving, app)
                .on_click(cx.listener(move |this, _, window, cx| this.save_key(save.clone(), input.clone(), window, cx)))
                .into_any_element(),
        );
        wizard_row(&provider.name, state, actions, app)
    }
}

fn section_heading(title: SharedString, app: &AppTheme) -> Div {
    h_flex()
        .w_full()
        .gap(px(10.))
        .child(div().flex_none().text_size(app.font_micro).font_weight(fonts::TITLE).text_color(app.text).child(title.to_uppercase()))
        .child(div().flex_1().h(px(1.)).bg(app.border))
}

fn wizard_section(title: SharedString, rows: Vec<AnyElement>, app: &AppTheme) -> Div {
    let list = v_flex().w_full().rounded(app.radius_lg).border_1().border_color(app.border_muted).overflow_hidden().children(
        rows.into_iter().enumerate().map(|(index, row)| div().w_full().when(index > 0, |row| row.border_t_1().border_color(app.border_muted)).child(row)),
    );
    v_flex().w_full().gap(px(10.)).child(section_heading(title, app)).child(list)
}

fn wizard_row(name: &str, state: Div, actions: Vec<AnyElement>, app: &AppTheme) -> Div {
    h_flex()
        .w_full()
        .px(px(24.))
        .py(px(12.))
        .gap(px(10.))
        .hover(|style| style.bg(app.hover))
        .child(
            v_flex()
                .flex_1()
                .min_w(px(150.))
                .gap(px(5.))
                .child(div().text_size(app.font_ui).font_weight(fonts::TITLE).text_color(app.text).child(name.to_owned()))
                .child(state),
        )
        .child(h_flex().flex_none().gap(px(10.)).children(actions))
}

impl Render for ProvidersPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let Some(page) = self.page.clone() else {
            let line = if self.core.is_some() { t(cx, "Loading providers…") } else { t(cx, "Not connected") };
            return v_flex().w_full().py(px(48.)).items_center().child(muted(line, &app)).into_any_element();
        };
        if page.managed_by_client {
            return v_flex().w_full().child(muted(t(cx, "Finish provider setup on the desktop."), &app)).into_any_element();
        }
        let sections = match self.mode {
            PanelMode::Settings => self.settings_page(&page, &app, cx),
            PanelMode::Wizard => self.wizard_page(&page, &app, window, cx),
        };
        let error = self.error.clone().map(|(summary, detail)| error_notice(summary, detail, &app));
        v_flex().w_full().gap(px(if self.mode == PanelMode::Settings { 28. } else { 20. })).children(sections).children(error).into_any_element()
    }
}

/// The sign-in dialog's content (oauth-login-flow.tsx `OAuthLoginDialog`): the page to sign in on, a device code or a
/// paste field, the wait, and why a sign-in ended without completing. Closing it cancels a pending flow. MCP servers sign in
/// here too.
pub struct SignInView {
    core: Core,
    name: String,
    sign_in: SignIn,
    paste: Entity<InputState>,
    copied: bool,
    _poll: Option<Task<()>>,
}

impl SignInView {
    /// Opens the dialog and begins the sign-in.
    pub fn open(core: Core, provider: String, name: String, target: SignInTarget, window: &mut Window, cx: &mut App) -> Entity<SignInView> {
        let view = cx.new(|cx| SignInView::new(core, provider, name, target, window, cx));
        let (title, shown) = (t(cx, "Sign in"), view.clone());
        window.open_dialog(cx, move |dialog, _, _| {
            let entered = shown.clone();
            // The dialog would close by Enter, and the sign-in would be cancelled with it. In the field it hands the code in.
            dialog.title(title.clone()).w(px(460.)).child(shown.clone()).on_ok(move |_, window, cx| {
                entered.update(cx, |view, cx| if view.paste.focus_handle(cx).is_focused(window) { view.submit_paste(window, cx) } else { cx.propagate() });
                false
            })
        });
        view
    }

    fn new(core: Core, provider: String, name: String, target: SignInTarget, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (_, placeholder) = provider_model::paste_labels(&provider);
        let placeholder = t(cx, placeholder);
        let paste = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let mut view = SignInView { core, name, sign_in: SignIn::new(provider, target), paste, copied: false, _poll: None };
        view.begin(window, cx);
        view
    }

    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let begun = self.core.spawn(account::begin_sign_in(self.core.client.clone(), self.sign_in.provider.clone(), self.sign_in.target.clone()));
        self._poll = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = begun.await;
            let ok = this.update(cx, |view, cx| {
                view.sign_in
                    .on_begun(answer.map_or_else(|| Err(account::NOT_STARTED.to_owned()), |answer| answer.map_err(|error| account::sign_in_error(&error))));
                cx.notify();
            });
            if ok.is_err() {
                return;
            }
            // Follow the flow's status until it ends or the dialog closes. A saved sign-in may have been enough from the start.
            while let Ok((core, target, flow, completed)) = this.update(cx, |view, _| {
                let flow = view.sign_in.pending_flow().map(str::to_owned);
                (view.core.clone(), view.sign_in.target.clone(), flow, view.sign_in.completed())
            }) {
                if completed {
                    // Mixdog reads the provider setup again, then the dialog closes. The page of MCP servers follows by itself.
                    let refreshed = target == SignInTarget::McpServer
                        || matches!(core.spawn(account::refresh_provider_setup(core.client.clone(), true)).await, Some(Ok(_)));
                    let _ = this.update_in(cx, |view, window, cx| {
                        if refreshed {
                            window.close_dialog(cx);
                        } else {
                            view.sign_in.refresh_failed = true;
                            cx.notify();
                        }
                    });
                    break;
                }
                let Some(flow) = flow else { break };
                cx.background_executor().timer(Duration::from_millis(account::STATUS_POLL_MS)).await;
                let answer = core.spawn(account::sign_in_status(core.client.clone(), target, flow)).await;
                let read = this.update(cx, |view, cx| {
                    if view.sign_in.on_status(answer.map_or_else(|| Err(String::new()), |answer| answer.map_err(|error| account::error_text(&error)))) {
                        cx.notify();
                    }
                });
                if read.is_err() {
                    break;
                }
            }
        }));
    }

    fn submit_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.paste.read(cx).value().to_string();
        let Some(flow) = self.sign_in.pending_flow().map(str::to_owned) else { return };
        if code.trim().is_empty() {
            return;
        }
        self.paste.update(cx, |state, cx| state.set_value("", window, cx));
        self.sign_in.on_paste_sent();
        let answer = self.core.spawn(account::complete_sign_in(self.core.client.clone(), flow, code));
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |view, cx| {
                view.sign_in.on_pasted(answer.map_or_else(|| Err(String::new()), |answer| answer.map_err(|error| account::error_text(&error))));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Why the sign-in failed. Where nothing could be reached, the way to the proxy stands below it.
    fn failed(&self, summary: SharedString, said: Option<&str>, app: &AppTheme, cx: &App) -> Div {
        if !said.is_some_and(network::unreached) {
            // The core's own words, which no catalog has, stay as they came.
            return error_notice(summary, said.map(|said| t(cx, said)), app);
        }
        let why = format!("{} {}", t(cx, network::NO_SIGN_IN), t(cx, network::NO_WAY_OUT));
        let provider = (self.sign_in.target != SignInTarget::McpServer).then(|| self.sign_in.provider.clone());
        let core = self.core.clone();
        let way = action("sign-in-proxy", t(cx, "Proxy settings"), Look::Plain, true, app)
            .on_click(move |_, window, cx| network::open(core.clone(), provider.clone(), window, cx));
        v_flex().w_full().gap(px(8.)).child(error_notice(summary, Some(why.into()), app)).child(h_flex().child(way))
    }

    fn copy_link(&mut self, url: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(url));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            let _ = this.update(cx, |view, cx| {
                view.copied = false;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Drop for SignInView {
    /// The dialog closed, whatever closed it: a pending flow is cancelled (a settling one is left to finish).
    fn drop(&mut self) {
        if let Some(flow) = self.sign_in.close() {
            drop(self.core.spawn(account::cancel_sign_in(self.core.client.clone(), self.sign_in.target.clone(), flow)));
        }
    }
}

impl Render for SignInView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let flow = self.sign_in.flow().cloned();
        let pending = matches!(self.sign_in.phase, SignInPhase::Starting) || flow.as_ref().is_some_and(|flow| !flow.state.terminal());
        let settling = flow.as_ref().is_some_and(|flow| flow.settling);
        let mut body = v_flex().w_full().gap(px(14.)).text_size(app.font_ui);
        body = body.child(div().text_size(app.font_meta).text_color(app.text_muted).child(self.name.clone()));
        if let Some(flow) = &flow {
            if let Some(url) = flow.page_url().map(str::to_owned) {
                let host = flow.page_host().unwrap_or_default();
                let (open, copy) = (url.clone(), url);
                let copy_label = if self.copied { t(cx, "Copied") } else { t(cx, "Copy link") };
                body = body.child(
                    h_flex()
                        .w_full()
                        .gap(px(10.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(app.radius_lg)
                        .bg(app.surface_plate)
                        .border_1()
                        .border_color(app.border_muted)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().font_weight(fonts::LABEL).text_color(app.text).child(host))
                                .child(div().text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "Sign in in the browser"))),
                        )
                        .child(action("sign-in-open", t(cx, "Open again"), Look::Plain, true, &app).on_click(move |_, _, cx| cx.open_url(&open)))
                        .child(
                            action("sign-in-copy", copy_label, Look::Plain, true, &app)
                                .on_click(cx.listener(move |this, _, _, cx| this.copy_link(copy.clone(), cx))),
                        ),
                );
            }
            if let Some(code) = flow.code_to_enter() {
                body = body.child(
                    v_flex().gap(px(6.)).child(div().text_color(app.text_muted).child(t(cx, "Enter this code on the sign-in page"))).child(
                        div()
                            .px(px(12.))
                            .py(px(8.))
                            .rounded(app.radius_md)
                            .bg(app.bg_base)
                            .border_1()
                            .border_color(app.border)
                            .text_size(app.font_body)
                            .font_weight(fonts::TITLE)
                            .code_font(cx)
                            .child(code.to_owned()),
                    ),
                );
            }
            if flow.shows_paste() {
                let (title, _) = provider_model::paste_labels(&flow.provider);
                body = body.child(
                    v_flex()
                        .gap(px(6.))
                        .child(div().font_weight(fonts::LABEL).text_color(app.text).child(t(cx, title)))
                        .child(
                            h_flex().gap(px(8.)).child(div().flex_1().child(field(&self.paste, &app))).child(
                                action("sign-in-complete", t(cx, "Complete"), Look::Primary, !self.sign_in.pasted, &app)
                                    .on_click(cx.listener(|this, _, window, cx| this.submit_paste(window, cx))),
                            ),
                        )
                        .when_some(self.sign_in.paste_error.clone(), |paste, error| {
                            if network::unreached(&error) {
                                return paste.child(self.failed(t(cx, "Sign-in didn't finish."), Some(&error), &app, cx));
                            }
                            paste.child(div().text_size(app.font_meta).text_color(app.danger).child(error))
                        }),
                );
            }
        }
        // The wait, or what the flow came to.
        let wait = if pending {
            h_flex().gap(px(8.)).text_color(app.text_muted).child(WorkingMark::new(app.status_running)).child(t(cx, "Waiting…"))
        } else if let Some(flow) = &flow {
            let status = flow.state.status();
            h_flex().child(status_pill(&status, &app, cx))
        } else {
            h_flex()
        };
        body = body.child(wait);
        if let Some(failure) = flow.as_ref().and_then(flow_failure) {
            let summary = match failure.recovery {
                Some(recovery) => SharedString::from(format!("{} {}", t(cx, failure.summary), t(cx, recovery))),
                None => t(cx, failure.summary),
            };
            let detail = failure.detail.as_deref().map(provider_model::failure_reason_summary);
            body = body.child(self.failed(summary, detail.as_deref(), &app, cx));
        }
        if let SignInPhase::Failed(message) = &self.sign_in.phase {
            body = body.child(self.failed(t(cx, "Sign-in didn't finish."), Some(message), &app, cx));
        }
        if self.sign_in.status_failed {
            let key = if self.sign_in.provider == "cursor-oauth" { "Cursor OAuth status could not be checked." } else { "OAuth status could not be checked." };
            body = body.child(error_notice(t(cx, key), None, &app));
        }
        if self.sign_in.refresh_failed {
            body = body.child(error_notice(t(cx, "Connected, but provider status could not be refreshed."), None, &app));
        }
        let close_label = if pending && !settling { t(cx, "Cancel") } else { t(cx, "Close") };
        body.child(DialogFooter::new().child(action("sign-in-close", close_label, Look::Plain, true, &app).on_click(|_, window, cx| window.close_dialog(cx))))
    }
}

/// What the custom provider form is doing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Working {
    Idle,
    Test,
    Save,
}

/// The add form for a custom OpenAI-compatible provider (custom-provider-section.tsx `CustomProviderForm`, without
/// the environment-variable key, headers, request body and additional keys): name, API format, base URL, key or none,
/// models typed or discovered; Test connection, Save.
pub struct CustomProviderView {
    core: Core,
    name: Entity<InputState>,
    base_url: Entity<InputState>,
    api_key: Entity<InputState>,
    model: Entity<InputState>,
    protocol: Protocol,
    keyless: bool,
    models: Vec<String>,
    discovered: Vec<String>,
    working: Working,
    attempt: u64,
    name_problem: Option<SharedString>,
    test: Option<(bool, SharedString, Option<SharedString>)>,
    save_error: Option<(SharedString, Option<SharedString>)>,
    discovery_error: Option<(SharedString, Option<SharedString>)>,
}

impl CustomProviderView {
    fn new(core: Core, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx));
        let base_url = cx.new(|cx| InputState::new(window, cx).placeholder("https://api.example.com/v1"));
        let key_placeholder = t(cx, "API key");
        let api_key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(key_placeholder));
        let model_placeholder = t(cx, "Model ID");
        let model = cx.new(|cx| InputState::new(window, cx).placeholder(model_placeholder));
        name.update(cx, |state, cx| state.focus(window, cx));
        CustomProviderView {
            core,
            name,
            base_url,
            api_key,
            model,
            protocol: Protocol::OpenAiChat,
            keyless: false,
            models: Vec::new(),
            discovered: Vec::new(),
            working: Working::Idle,
            attempt: 0,
            name_problem: None,
            test: None,
            save_error: None,
            discovery_error: None,
        }
    }

    fn draft(&self, cx: &App) -> CustomDraft {
        CustomDraft {
            name: self.name.read(cx).value().to_string(),
            protocol: self.protocol,
            base_url: self.base_url.read(cx).value().to_string(),
            keyless: self.keyless,
            api_key: self.api_key.read(cx).value().to_string(),
            models: self.models.clone(),
            model_draft: self.model.read(cx).value().to_string(),
        }
    }

    fn clear_outcome(&mut self) {
        self.test = None;
        self.save_error = None;
    }

    fn add_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.model.read(cx).value().trim().to_owned();
        if !id.is_empty() && !self.models.contains(&id) {
            self.models.push(id);
        }
        self.model.update(cx, |state, cx| state.set_value("", window, cx));
        self.clear_outcome();
        cx.notify();
    }

    fn input(&mut self, cx: &mut Context<Self>) -> Option<Value> {
        match self.draft(cx).input() {
            Ok(input) => Some(input),
            Err(notice) => {
                let (summary, detail) = notice_text(&notice, cx);
                self.save_error = Some((summary, detail));
                cx.notify();
                None
            }
        }
    }

    fn start(&mut self, working: Working) -> u64 {
        self.attempt += 1;
        self.working = working;
        self.attempt
    }

    fn refresh_models(&mut self, cx: &mut Context<Self>) {
        // As Mixdog's Refresh models: a save error goes, the last test's result stays.
        self.save_error = None;
        let Some(input) = self.input(cx) else { return };
        let mine = self.start(Working::Test);
        let found = self.core.spawn(account::discover_custom(self.core.client.clone(), input));
        cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |view, cx| {
                if view.attempt != mine {
                    return;
                }
                view.working = Working::Idle;
                match found {
                    Some(Ok(found)) => {
                        view.discovered = provider_model::discovered_models(&found);
                        view.discovery_error = provider_model::discovery_error(&found).map(|error| notice_text(&provider_model::discovery_failure(&error), cx));
                    }
                    Some(Err(error)) => view.discovery_error = Some(notice_text(&provider_model::failure_notice(&account::error_text(&error)), cx)),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn test_connection(&mut self, cx: &mut Context<Self>) {
        self.clear_outcome();
        let Some(input) = self.input(cx) else { return };
        let mine = self.start(Working::Test);
        let result = self.core.spawn(account::test_custom(self.core.client.clone(), input));
        cx.spawn(async move |this, cx| {
            let result = result.await;
            let _ = this.update(cx, |view, cx| {
                if view.attempt != mine {
                    return;
                }
                view.working = Working::Idle;
                match result {
                    Some(Ok(result)) => {
                        let outcome = provider_model::test_outcome(&result);
                        let (summary, detail) = notice_text(&outcome.notice(), cx);
                        view.test = Some((matches!(outcome, TestOutcome::Connected { .. }), summary, detail));
                    }
                    Some(Err(error)) => {
                        let (summary, detail) = notice_text(&provider_model::failure_notice(&account::error_text(&error)), cx);
                        view.test = Some((false, summary, detail));
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Mixdog's save: the name and key prechecks; without a listed model a discovery first, whose failure stops the
    /// save; then `account/saveCustomProvider`, which closes the form.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_outcome();
        let draft = self.draft(cx);
        self.name_problem = draft.name_error().map(|notice| notice_text(&notice, cx).0);
        if self.name_problem.is_some() {
            cx.notify();
            return;
        }
        if draft.needs_key() {
            self.save_error = Some((t(cx, "No API key"), None));
            cx.notify();
            return;
        }
        let Some(input) = self.input(cx) else { return };
        let mine = self.start(Working::Save);
        let client = self.core.client.clone();
        let needs_discovery = draft.models.is_empty() && draft.model_draft.trim().is_empty();
        let saving = self.core.spawn(async move {
            if needs_discovery {
                let found = account::discover_custom(client.clone(), input.clone()).await?;
                if let Some(error) = provider_model::discovery_error(&found) {
                    return Ok(Err(error));
                }
            }
            account::save_custom(client, input).await.map(Ok)
        });
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.attempt != mine {
                    return;
                }
                view.working = Working::Idle;
                match saved {
                    Some(Ok(Ok(_))) => window.close_dialog(cx),
                    Some(Ok(Err(error))) => view.save_error = Some(notice_text(&provider_model::discovery_failure(&error), cx)),
                    Some(Err(error)) => view.save_error = Some(notice_text(&provider_model::failure_notice(&account::error_text(&error)), cx)),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for CustomProviderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let busy = self.working != Working::Idle;
        let label = |text: SharedString| div().text_size(app.font_meta).font_weight(fonts::LABEL).text_color(app.text).child(text);
        let protocols = h_flex().gap(px(4.)).p(px(2.)).rounded(app.radius_md).bg(app.hover).children(Protocol::ALL.map(|protocol| {
            let selected = protocol == self.protocol;
            div()
                .id(protocol.value())
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(app.radius_sm)
                .text_size(app.font_meta)
                .cursor_pointer()
                .when(selected, |button| button.bg(app.bg_base).text_color(app.text).font_weight(fonts::LABEL))
                .when(!selected, |button| button.text_color(app.text_muted).hover(|style| style.text_color(app.text)))
                .child(protocol.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.protocol = protocol;
                    this.clear_outcome();
                    cx.notify();
                }))
        }));
        let models = v_flex()
            .gap(px(6.))
            .child(label(t(cx, "Add models manually")))
            .child(muted(t(cx, "Optional. Leave empty to discover models automatically."), &app))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(div().flex_1().child(field(&self.model, &app)))
                    .child(
                        action("custom-add-model", t(cx, "Add model"), Look::Plain, !busy, &app)
                            .on_click(cx.listener(|this, _, window, cx| this.add_model(window, cx))),
                    )
                    .child(
                        action("custom-refresh-models", t(cx, "Refresh models"), Look::Plain, !busy, &app)
                            .on_click(cx.listener(|this, _, _, cx| this.refresh_models(cx))),
                    ),
            )
            .children(self.models.iter().enumerate().map(|(index, id)| {
                h_flex()
                    .gap(px(8.))
                    .px(px(10.))
                    .h(px(28.))
                    .rounded(app.radius_md)
                    .bg(app.surface_plate)
                    .child(div().flex_1().truncate().text_size(app.font_meta).child(id.clone()))
                    .child(
                        div()
                            .id(("custom-remove-model", index))
                            .cursor_pointer()
                            .text_color(app.icon_muted)
                            .hover(|style| style.text_color(app.text))
                            .child(Icon::new(IconName::Close).size(px(12.)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if index < this.models.len() {
                                    this.models.remove(index);
                                }
                                this.clear_outcome();
                                cx.notify();
                            })),
                    )
            }))
            .when(!self.discovered.is_empty(), |list| list.child(muted(listed(&cx.global::<I18n>().0, &self.discovered), &app)));
        let keyless = self.keyless;
        let mut body = v_flex()
            .w_full()
            .gap(px(12.))
            .text_size(app.font_ui)
            .child(v_flex().gap(px(6.)).child(label(t(cx, "Display name"))).child(field(&self.name, &app)))
            .when_some(self.name_problem.clone(), |form, problem| form.child(div().text_size(app.font_meta).text_color(app.danger).child(problem)))
            .child(v_flex().gap(px(6.)).child(label(t(cx, "API format"))).child(protocols))
            .child(v_flex().gap(px(6.)).child(label(t(cx, "Base URL"))).child(field(&self.base_url, &app)))
            .when(!keyless, |form| form.child(v_flex().gap(px(6.)).child(label(t(cx, "API key"))).child(field(&self.api_key, &app))))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(Switch::new("custom-keyless").checked(keyless).on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.keyless = *checked;
                        this.clear_outcome();
                        cx.notify();
                    })))
                    .child(div().text_color(app.text).child(t(cx, "No authentication (local server)"))),
            )
            .child(models);
        if busy {
            body = body.child(muted(t(cx, "Waiting for the service to list its models. This can take up to a minute; you can stop waiting."), &app));
        }
        if let Some((summary, detail)) = self.discovery_error.clone() {
            body = body.child(error_notice(summary, detail, &app));
        }
        if let Some((ok, summary, detail)) = self.test.clone() {
            body = body.child(if ok { success_notice(summary, &app) } else { error_notice(summary, detail, &app) });
        }
        if let Some((summary, detail)) = self.save_error.clone() {
            body = body.child(error_notice(summary, detail, &app));
        }
        let ready = !self.base_url.read(cx).value().trim().is_empty();
        let test_label = if self.working == Working::Test { t(cx, "Testing…") } else { t(cx, "Test connection") };
        let footer = DialogFooter::new()
            .child(action("custom-test", test_label, Look::Plain, !busy && ready, &app).on_click(cx.listener(|this, _, _, cx| this.test_connection(cx))))
            .child(if busy {
                action("custom-stop", t(cx, "Stop waiting"), Look::Plain, true, &app)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.attempt += 1;
                        this.working = Working::Idle;
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                action("custom-cancel", t(cx, "Cancel"), Look::Plain, true, &app).on_click(|_, window, cx| window.close_dialog(cx)).into_any_element()
            })
            .child(action("custom-save", t(cx, "Save"), Look::Primary, !busy, &app).on_click(cx.listener(|this, _, window, cx| this.save(window, cx))));
        body.child(footer)
    }
}
