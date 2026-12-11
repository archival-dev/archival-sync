//! A member's account on the hosted service: their networks, and who and what belongs to one.

use crate::{
    host::Answer,
    remote::{self, Remote},
    source::Source,
    text, Account, App, Confirmation, Connection, Device, DeviceKind, Event, Host, HostedNetwork,
    Key, Member, NoticeKind, PendingDevice, Route, Standing,
};
use archival_sync_hosted::{self as hosted, Bearer, HostedStore, Method, Service};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::sync::Arc;

struct SessionBearer<H>(Arc<H>);

async fn session<H: Host>(host: &H) -> hosted::Result<String> {
    let token = host.session_token().await;
    token.ok_or_else(|| hosted::Error("not signed in".into()))
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait::async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait::async_trait(?Send))]
impl<H: Host> Bearer for SessionBearer<H> {
    async fn bearer(&self) -> hosted::Result<String> {
        session(&*self.0).await
    }
}

impl<H: Host> App<H> {
    pub(crate) fn start_account(&self) {
        let enrollment = self.host.recall(Key::Enrollment);
        self.update(|state| {
            state.account = Some(Account {
                enrollment: enrollment.and_then(|saved| serde_json::from_str(&saved).ok()),
                ..Account::default()
            })
        });
    }

    fn account(&self, change: impl FnOnce(&mut Account)) {
        self.update(|state| {
            if let Some(account) = &mut state.account {
                change(account);
            }
        });
    }

    /// Shows a failed call to the service as a notice.
    fn settled(&self, result: Answer<()>) {
        if let Err(error) = result {
            self.fail(NoticeKind::AccountFailed, error);
        }
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Answer<T> {
        let token = session(&*self.host).await.map_err(text)?;
        Service::new(&self.host.service())
            .call(method, path, Some(&token), body)
            .await
            .map_err(text)
    }

    /// The id of the network being shown.
    fn network_name(&self, id: &str) -> String {
        let networks = self.state().account.and_then(|account| account.networks);
        let named = networks
            .unwrap_or_default()
            .into_iter()
            .find(|n| n.id == id);
        named.map(|network| network.name).unwrap_or_default()
    }

    fn current(&self) -> Answer<String> {
        let current = self.state().account.and_then(|account| account.current);
        Ok(current.ok_or("no network is open")?.id)
    }

    async fn signed_in(&self, user: Option<String>) -> Answer<()> {
        let signed_in = user.is_some();
        self.account(|account| {
            account.signed_in = Some(signed_in);
            account.user = user;
            if !signed_in {
                account.networks = None;
                account.invitations = None;
                account.billing = None;
                account.invoices = None;
            }
        });
        if signed_in {
            // The member may be back from changing their plan at the payment provider.
            let billing = self
                .call(Method::GET, "/account?refresh=true", None)
                .await?;
            self.account(|account| account.billing = Some(billing));
            self.load_account().await?;
            if self.state().route == Route::Invoices {
                self.load_invoices().await?;
            }
        }
        Ok(())
    }

    async fn load_invoices(&self) -> Answer<()> {
        let invoices = self.call(Method::GET, "/account/invoices", None).await?;
        self.account(|account| account.invoices = Some(invoices));
        Ok(())
    }

    /// Reads what the plan's screens show, for a member who is signed in.
    pub(crate) async fn load_billing(&self) {
        let state = self.state();
        if state.account.and_then(|account| account.signed_in) != Some(true) {
            return;
        }
        let loaded = match state.route {
            Route::Usage => self.load_account().await,
            Route::Invoices => self.load_invoices().await,
            _ => Ok(()),
        };
        self.settled(loaded);
    }

    async fn load_account(&self) -> Answer<()> {
        let networks = self.call(Method::GET, "/networks", None).await?;
        let invitations = self.call(Method::GET, "/invitations", None).await?;
        let billing = self.call(Method::GET, "/account", None).await?;
        self.account(|account| {
            account.networks = Some(networks);
            account.invitations = Some(invitations);
            account.billing = Some(billing);
        });
        Ok(())
    }

    /// Sends the member to the page the service answers `path` with.
    async fn visit(&self, path: &str) -> Answer<()> {
        #[derive(serde::Deserialize)]
        struct Page {
            url: String,
        }
        let page: Page = self.call(Method::POST, path, None).await?;
        self.host.open_url(&page.url);
        Ok(())
    }

    pub(crate) async fn load_members(&self) -> Answer<()> {
        let Ok(network) = self.current() else {
            return Ok(());
        };
        let members = self
            .call(Method::GET, &format!("/networks/{network}/members"), None)
            .await?;
        let devices = self
            .call(Method::GET, &format!("/networks/{network}/devices"), None)
            .await?;
        self.account(|account| {
            account.members = Some(members);
            account.devices = Some(devices);
        });
        Ok(())
    }

    /// The person left the network they were shown.
    pub(crate) async fn left(&self) {
        self.account(|account| {
            account.current = None;
            account.members = None;
            account.devices = None;
        });
        let loaded = self.load_account().await;
        self.settled(loaded);
    }

    /// Shows the network `source` reads; `false` if it could not be read.
    async fn show(&self, source: Source, name: Option<String>, read_only: bool) -> bool {
        let source = Arc::new(source);
        self.update(|state| {
            state.connection = Connection::Connecting;
            state.notice = None;
        });
        match source.network().await {
            Ok(network) => {
                *self.source.lock().unwrap() = Some(source);
                self.update(|state| {
                    state.connection = Connection::Connected;
                    state.network = Some(network);
                    state.name = name;
                    state.read_only = read_only;
                });
                self.load().await;
                true
            }
            Err(error) => {
                self.update(|state| state.connection = Connection::None);
                self.fail(NoticeKind::ConnectFailed, error);
                false
            }
        }
    }

    /// The machine id changes made here are authored under.
    fn machine(&self) -> String {
        self.host.recall(Key::Machine).unwrap_or_else(|| {
            let id = remote::machine_id();
            self.host.remember(Key::Machine, Some(&id));
            id
        })
    }

    async fn open(&self, id: &str) -> Answer<()> {
        let account = self.state().account.unwrap_or_default();
        let networks = account.networks.unwrap_or_default();
        let network = networks.into_iter().find(|network| network.id == id);
        let network = network.ok_or("not a network of this account")?;
        let location = format!("{}/{}", self.host.service(), network.id);
        let bearer: Arc<dyn Bearer> = Arc::new(SessionBearer(self.host.clone()));
        let store = HostedStore::new(&location, bearer).map_err(text)?;
        let remote = Remote::new(store, self.machine(), account.user.unwrap_or_default());
        let source = Source::Remote(Box::new(remote));
        self.account(|account| account.opening = true);
        let read_only = network.standing != Standing::Ok;
        if self
            .show(source, Some(network.name.clone()), read_only)
            .await
        {
            self.account(|account| account.current = Some(network));
            if self.state().route == Route::Members {
                self.load().await;
            }
        }
        self.account(|account| account.opening = false);
        Ok(())
    }

    async fn approve(&self, network: &str) -> Answer<()> {
        let pending = self.state().account.and_then(|account| account.enrollment);
        let Some(PendingDevice {
            code, kind, name, ..
        }) = pending
        else {
            return Ok(());
        };
        let kind = match kind {
            DeviceKind::Machine => hosted::Kind::Machine,
            DeviceKind::Viewer => hosted::Kind::Viewer,
        };
        let token = session(&*self.host).await.map_err(text)?;
        let service = Service::new(&self.host.service());
        hosted::approve(&service, &token, &code, network, kind, &name)
            .await
            .map_err(text)?;
        self.host.remember(Key::Enrollment, None);
        self.account(|account| {
            if let Some(enrollment) = &mut account.enrollment {
                enrollment.approved = true;
            }
        });
        Ok(())
    }

    pub(crate) async fn account_event(&self, event: Event) {
        let result: Answer<()> = async {
            match event {
                Event::Session { user } => self.signed_in(user).await?,
                Event::SessionFailed { detail } => return Err(detail),
                Event::SignIn => self.host.sign_in(),
                Event::SignOut => {
                    self.host.sign_out().await;
                    self.signed_in(None).await?;
                }
                Event::OpenNetwork { network } => self.open(&network).await?,
                Event::CreateNetwork { name } => {
                    let _: Value = self
                        .call(Method::POST, "/networks", Some(json!({ "name": name })))
                        .await?;
                    self.load_account().await?;
                }
                Event::AcceptInvitation { network } => {
                    let path = format!("/networks/{network}/accept");
                    let _: Value = self.call(Method::POST, &path, None).await?;
                    self.load_account().await?;
                }
                Event::Invite { email } => {
                    let path = format!("/networks/{}/members", self.current()?);
                    let body = json!({ "email": email });
                    let members: Vec<Member> = self.call(Method::POST, &path, Some(body)).await?;
                    self.account(|account| account.members = Some(members));
                }
                Event::RemoveMember { email } => {
                    self.confirm(Confirmation::RemoveMember { email });
                }
                Event::RevokeDevice { device } => {
                    let devices = self.state().account.and_then(|account| account.devices);
                    let named = devices
                        .unwrap_or_default()
                        .into_iter()
                        .find(|d| d.id == device);
                    let name = named.map(|device| device.name).unwrap_or_default();
                    self.confirm(Confirmation::RevokeDevice { device, name });
                }
                Event::Enroll { code, kind, name } => {
                    let pending = PendingDevice {
                        code,
                        kind,
                        name,
                        approved: false,
                    };
                    let saved = serde_json::to_string(&pending).ok();
                    self.host.remember(Key::Enrollment, saved.as_deref());
                    self.account(|account| account.enrollment = Some(pending));
                }
                Event::ApproveEnrollment { network } => self.approve(&network).await?,
                Event::DismissEnrollment => {
                    self.host.remember(Key::Enrollment, None);
                    self.account(|account| account.enrollment = None);
                }
                Event::Subscribe => self.visit("/account/checkout").await?,
                Event::ManageBilling => self.visit("/account/portal").await?,
                Event::DeleteNetwork { network } => {
                    let name = self.network_name(&network);
                    self.confirm(Confirmation::DeleteNetwork { network, name });
                }
                Event::LeaveNetwork { network } => {
                    let name = self.network_name(&network);
                    self.confirm(Confirmation::LeaveNetwork { network, name });
                }
                Event::DeclineInvitation { network } => {
                    let path = format!("/networks/{network}/decline");
                    let invitations = self.call(Method::POST, &path, None).await?;
                    self.account(|account| account.invitations = Some(invitations));
                }
                Event::RenameNetwork { name } => {
                    let path = format!("/networks/{}", self.current()?);
                    let body = json!({ "name": name });
                    let renamed: HostedNetwork = self.call(Method::PATCH, &path, Some(body)).await?;
                    self.update(|state| state.name = Some(renamed.name.clone()));
                    self.account(|account| account.current = Some(renamed));
                    self.load_account().await?;
                }
                Event::OfferNetwork { email } => self.confirm(Confirmation::OfferNetwork { email }),
                Event::WithdrawOffer => {
                    let path = format!("/networks/{}/owner", self.current()?);
                    let members: Vec<Member> = self.call(Method::DELETE, &path, None).await?;
                    self.account(|account| account.members = Some(members));
                }
                Event::AcceptNetwork { network } => {
                    let name = self.network_name(&network);
                    self.confirm(Confirmation::AcceptNetwork { network, name });
                }
                Event::DeleteAccount => self.confirm(Confirmation::DeleteAccount),
                _ => {}
            }
            Ok(())
        }
        .await;
        self.settled(result);
    }

    pub(crate) async fn account_confirmed(&self, confirmed: Confirmation) {
        let result: Answer<()> = async {
            match confirmed {
                Confirmation::RemoveMember { email } => {
                    let path = format!("/networks/{}/members", self.current()?);
                    let body = json!({ "email": email });
                    let members: Vec<Member> = self.call(Method::DELETE, &path, Some(body)).await?;
                    self.account(|account| account.members = Some(members));
                }
                Confirmation::RevokeDevice { device, .. } => {
                    let path = format!("/networks/{}/devices/{device}", self.current()?);
                    let devices: Vec<Device> = self.call(Method::DELETE, &path, None).await?;
                    self.account(|account| account.devices = Some(devices));
                }
                Confirmation::DeleteNetwork { network, .. } => {
                    let path = format!("/networks/{network}");
                    let _: Value = self.call(Method::DELETE, &path, None).await?;
                    self.load_account().await?;
                }
                Confirmation::LeaveNetwork { network, .. } => {
                    let path = format!("/networks/{network}/leave");
                    let _: Value = self.call(Method::POST, &path, None).await?;
                    self.account(|account| {
                        if account
                            .current
                            .as_ref()
                            .is_some_and(|current| current.id == network)
                        {
                            account.current = None;
                            account.members = None;
                            account.devices = None;
                        }
                    });
                    self.load_account().await?;
                }
                Confirmation::OfferNetwork { email } => {
                    let path = format!("/networks/{}/owner", self.current()?);
                    let body = json!({ "email": email });
                    let members: Vec<Member> = self.call(Method::POST, &path, Some(body)).await?;
                    self.account(|account| account.members = Some(members));
                }
                Confirmation::AcceptNetwork { network, .. } => {
                    let path = format!("/networks/{network}/owner/accept");
                    let owned: HostedNetwork = self.call(Method::POST, &path, None).await?;
                    self.account(|account| {
                        if let Some(current) = account.current.as_mut().filter(|c| c.id == owned.id) {
                            *current = owned;
                        }
                    });
                    self.load_account().await?;
                    if self.state().route == Route::Members {
                        self.load_members().await?;
                    }
                }
                Confirmation::DeleteAccount => {
                    let _: Value = self.call(Method::DELETE, "/account", None).await?;
                    self.load_account().await?;
                }
                _ => {}
            }
            Ok(())
        }
        .await;
        self.settled(result);
    }
}
