//! A member's account on the hosted service: their folders, and who and what belongs to one.

use crate::{
    host::Answer,
    remote::{self, Remote},
    source::Source,
    text, Account, App, Confirmation, Connection, Device, DeviceKind, Event, Host, HostedFolder,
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

    /// The name of the folder `id`.
    fn folder_name(&self, id: &str) -> String {
        let folders = self.state().account.and_then(|account| account.folders);
        let named = folders.unwrap_or_default().into_iter().find(|f| f.id == id);
        named.map(|folder| folder.name).unwrap_or_default()
    }

    fn current(&self) -> Answer<String> {
        let current = self.state().account.and_then(|account| account.current);
        Ok(current.ok_or("no folder is open")?.id)
    }

    async fn signed_in(&self, user: Option<String>) -> Answer<()> {
        let signed_in = user.is_some();
        self.account(|account| {
            account.signed_in = Some(signed_in);
            account.user = user;
            if !signed_in {
                account.folders = None;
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
        let folders = self.call(Method::GET, "/folders", None).await?;
        let invitations = self.call(Method::GET, "/invitations", None).await?;
        let billing = self.call(Method::GET, "/account", None).await?;
        self.account(|account| {
            account.folders = Some(folders);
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
        let Ok(folder) = self.current() else {
            return Ok(());
        };
        let members = self
            .call(Method::GET, &format!("/folders/{folder}/members"), None)
            .await?;
        let devices = self
            .call(Method::GET, &format!("/folders/{folder}/devices"), None)
            .await?;
        self.account(|account| {
            account.members = Some(members);
            account.devices = Some(devices);
        });
        Ok(())
    }

    /// The person left the folder they were shown.
    pub(crate) async fn left(&self) {
        self.account(|account| {
            account.current = None;
            account.members = None;
            account.devices = None;
        });
        let loaded = self.load_account().await;
        self.settled(loaded);
    }

    /// Shows the folder `source` reads; `false` if it could not be read.
    async fn show(&self, source: Source, name: Option<String>, read_only: bool) -> bool {
        let source = Arc::new(source);
        self.update(|state| {
            state.connection = Connection::Connecting;
            state.notice = None;
        });
        match source.heads().await {
            Ok(heads) => {
                *self.source.lock().unwrap() = Some(source);
                self.update(|state| {
                    state.connection = Connection::Connected;
                    state.heads = Some(heads);
                    state.name = name;
                    state.read_only = read_only;
                    state.show_deleted = false;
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
        let folders = account.folders.unwrap_or_default();
        let folder = folders.into_iter().find(|folder| folder.id == id);
        let folder = folder.ok_or("not a folder of this account")?;
        let location = format!("{}/{}", self.host.service(), folder.id);
        let bearer: Arc<dyn Bearer> = Arc::new(SessionBearer(self.host.clone()));
        let store = HostedStore::new(&location, bearer).map_err(text)?;
        let remote = Remote::new(store, self.machine(), account.user.unwrap_or_default());
        let source = Source::Remote(Box::new(remote));
        self.account(|account| account.opening = true);
        let read_only = folder.standing != Standing::Ok;
        if self
            .show(source, Some(folder.name.clone()), read_only)
            .await
        {
            self.account(|account| account.current = Some(folder));
            if self.state().route == Route::Members {
                self.load().await;
            }
        }
        self.account(|account| account.opening = false);
        Ok(())
    }

    async fn approve(&self, folder: Option<String>) -> Answer<()> {
        let pending = self.state().account.and_then(|account| account.enrollment);
        let Some(PendingDevice {
            code,
            kind,
            name,
            folder: synced,
            ..
        }) = pending
        else {
            return Ok(());
        };
        let target = match (folder, kind, synced) {
            (Some(folder), _, _) => hosted::Target::Existing(folder),
            (None, DeviceKind::Machine, Some(synced)) => hosted::Target::New(synced),
            (None, _, _) => return Err("choose a folder".into()),
        };
        let kind = match kind {
            DeviceKind::Machine => hosted::Kind::Machine,
            DeviceKind::Viewer => hosted::Kind::Viewer,
        };
        let token = session(&*self.host).await.map_err(text)?;
        let service = Service::new(&self.host.service());
        hosted::approve(&service, &token, &code, &target, kind, &name)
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
                Event::OpenHosted { folder } => self.open(&folder).await?,
                Event::AcceptInvitation { folder } => {
                    let path = format!("/folders/{folder}/accept");
                    let _: Value = self.call(Method::POST, &path, None).await?;
                    self.load_account().await?;
                }
                Event::Invite { email } => {
                    let path = format!("/folders/{}/members", self.current()?);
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
                Event::Enroll {
                    code,
                    kind,
                    name,
                    folder,
                } => {
                    let pending = PendingDevice {
                        code,
                        kind,
                        name,
                        folder,
                        approved: false,
                    };
                    let saved = serde_json::to_string(&pending).ok();
                    self.host.remember(Key::Enrollment, saved.as_deref());
                    self.account(|account| account.enrollment = Some(pending));
                }
                Event::ApproveEnrollment { folder } => self.approve(folder).await?,
                Event::DismissEnrollment => {
                    self.host.remember(Key::Enrollment, None);
                    self.account(|account| account.enrollment = None);
                }
                Event::Subscribe => self.visit("/account/checkout").await?,
                Event::ManageBilling => self.visit("/account/portal").await?,
                Event::DeleteFolder { folder } => {
                    let name = self.folder_name(&folder);
                    self.confirm(Confirmation::DeleteFolder { folder, name });
                }
                Event::LeaveFolder { folder } => {
                    let name = self.folder_name(&folder);
                    self.confirm(Confirmation::LeaveFolder { folder, name });
                }
                Event::DeclineInvitation { folder } => {
                    let path = format!("/folders/{folder}/decline");
                    let invitations = self.call(Method::POST, &path, None).await?;
                    self.account(|account| account.invitations = Some(invitations));
                }
                Event::RenameFolder { name } => {
                    let path = format!("/folders/{}", self.current()?);
                    let body = json!({ "name": name });
                    let renamed: HostedFolder = self.call(Method::PATCH, &path, Some(body)).await?;
                    self.update(|state| state.name = Some(renamed.name.clone()));
                    self.account(|account| account.current = Some(renamed));
                    self.load_account().await?;
                }
                Event::OfferOwnership { email } => {
                    self.confirm(Confirmation::OfferOwnership { email })
                }
                Event::WithdrawOffer => {
                    let path = format!("/folders/{}/owner", self.current()?);
                    let members: Vec<Member> = self.call(Method::DELETE, &path, None).await?;
                    self.account(|account| account.members = Some(members));
                }
                Event::AcceptOwnership { folder } => {
                    let name = self.folder_name(&folder);
                    self.confirm(Confirmation::AcceptOwnership { folder, name });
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
                    let path = format!("/folders/{}/members", self.current()?);
                    let body = json!({ "email": email });
                    let members: Vec<Member> = self.call(Method::DELETE, &path, Some(body)).await?;
                    self.account(|account| account.members = Some(members));
                }
                Confirmation::RevokeDevice { device, .. } => {
                    let path = format!("/folders/{}/devices/{device}", self.current()?);
                    let devices: Vec<Device> = self.call(Method::DELETE, &path, None).await?;
                    self.account(|account| account.devices = Some(devices));
                }
                Confirmation::DeleteFolder { folder, .. } => {
                    let path = format!("/folders/{folder}");
                    let _: Value = self.call(Method::DELETE, &path, None).await?;
                    self.load_account().await?;
                }
                Confirmation::LeaveFolder { folder, .. } => {
                    let path = format!("/folders/{folder}/leave");
                    let _: Value = self.call(Method::POST, &path, None).await?;
                    self.account(|account| {
                        if account
                            .current
                            .as_ref()
                            .is_some_and(|current| current.id == folder)
                        {
                            account.current = None;
                            account.members = None;
                            account.devices = None;
                        }
                    });
                    self.load_account().await?;
                }
                Confirmation::OfferOwnership { email } => {
                    let path = format!("/folders/{}/owner", self.current()?);
                    let body = json!({ "email": email });
                    let members: Vec<Member> = self.call(Method::POST, &path, Some(body)).await?;
                    self.account(|account| account.members = Some(members));
                }
                Confirmation::AcceptOwnership { folder, .. } => {
                    let path = format!("/folders/{folder}/owner/accept");
                    let owned: HostedFolder = self.call(Method::POST, &path, None).await?;
                    self.account(|account| {
                        if let Some(current) = account.current.as_mut().filter(|c| c.id == owned.id)
                        {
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
