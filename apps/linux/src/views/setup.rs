use super::button;
use crate::{app::Ctx, copy::t};
use adw::prelude::*;
use archival_sync_app::{Bucket, Event, State};
use gtk::glib;

pub struct Setup {
    pub root: adw::PreferencesPage,
    chosen: adw::ActionRow,
    choose: gtk::Button,
    bucket: adw::PreferencesGroup,
    connect: gtk::Button,
    join: adw::PreferencesGroup,
    continue_in_browser: gtk::Button,
    cancel: gtk::Button,
    open: gtk::Button,
    secret: adw::PasswordEntryRow,
}

fn group(title: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder().title(t(title)).build()
}

fn entry(group: &adw::PreferencesGroup, key: &str) -> adw::EntryRow {
    let row = adw::EntryRow::builder().title(t(key)).build();
    group.add(&row);
    row
}

fn machine_name(group: &adw::PreferencesGroup) -> adw::EntryRow {
    let row = entry(group, "setup.name.label");
    row.set_text(&glib::host_name());
    row
}

/// The person's name, or the one they log in with where the system has no other.
fn user_name() -> String {
    let name = glib::real_name();
    let named = !name.is_empty() && name != "Unknown";
    let name = if named { name } else { glib::user_name() };
    name.to_string_lossy().into_owned()
}

fn submit(group: &adw::PreferencesGroup, key: &str) -> gtk::Button {
    let submit = button(key, &["pill", "suggested-action"]);
    submit.set_halign(gtk::Align::Center);
    submit.set_margin_top(18);
    group.add(&submit);
    submit
}

impl Setup {
    pub fn new(ctx: &Ctx) -> Self {
        let root = adw::PreferencesPage::new();

        let folder = group("setup.title");
        let chosen = adw::ActionRow::builder().use_markup(false).build();
        chosen.add_css_class("property");
        chosen.set_title(&t("setup.folder.title"));
        let choose = button("setup.folder.choose", &[]);
        chosen.add_suffix(&choose);
        folder.add(&chosen);
        root.add(&folder);

        let bucket = group("setup.bucket.title");
        let endpoint = entry(&bucket, "connect.endpoint");
        let region = entry(&bucket, "connect.region");
        let name = entry(&bucket, "connect.bucket");
        let prefix = entry(&bucket, "connect.prefix");
        let access_key_id = entry(&bucket, "connect.access-key-id");
        let secret_access_key = adw::PasswordEntryRow::builder()
            .title(t("connect.secret-access-key"))
            .build();
        bucket.add(&secret_access_key);
        let machine = machine_name(&bucket);
        let user = entry(&bucket, "setup.user.label");
        user.set_text(&user_name());
        let connect = submit(&bucket, "setup.bucket.submit");
        root.add(&bucket);

        let join = group("setup.join.title");
        join.set_description(Some(&t("setup.join.intro")));
        let joining = machine_name(&join);
        let continue_in_browser = submit(&join, "setup.join");
        let cancel = button("confirm.cancel", &["pill"]);
        cancel.set_halign(gtk::Align::Center);
        cancel.set_margin_top(12);
        join.add(&cancel);
        root.add(&join);

        let already = group("setup.open.title");
        let open = button("setup.open", &[]);
        already.set_header_suffix(Some(&open));
        root.add(&already);

        let secret = secret_access_key.clone();
        let sending = ctx.clone();
        choose.connect_clicked(move |_| sending.send(Event::ChooseFolder));
        let sending = ctx.clone();
        open.connect_clicked(move |_| sending.send(Event::OpenFolder));
        let sending = ctx.clone();
        continue_in_browser.connect_clicked(move |_| {
            sending.send(Event::ConnectHosted {
                machine: joining.text().trim().to_string(),
            });
        });
        let sending = ctx.clone();
        cancel.connect_clicked(move |_| sending.send(Event::CancelSetup));
        let sending = ctx.clone();
        connect.connect_clicked(move |_| {
            let text = |row: &adw::EntryRow| row.text().trim().to_string();
            sending.send(Event::ConnectBucket {
                machine: text(&machine),
                user: text(&user),
                bucket: Bucket {
                    endpoint: text(&endpoint),
                    region: text(&region),
                    bucket: text(&name),
                    prefix: text(&prefix),
                    access_key_id: text(&access_key_id),
                    secret_access_key: secret_access_key.text().trim().to_string(),
                    session_token: None,
                },
            });
        });

        Setup {
            root,
            chosen,
            choose,
            bucket,
            connect,
            join,
            continue_in_browser,
            cancel,
            open,
            secret,
        }
    }

    pub fn forget_secret(&self) {
        self.secret.set_text("");
    }

    pub fn render(&self, state: &State) {
        let Some(folder) = &state.folder else {
            return;
        };
        let ready = folder.chosen.is_some() && !folder.setting_up;
        self.chosen.set_subtitle(
            &folder
                .chosen
                .clone()
                .unwrap_or_else(|| t("setup.folder.none")),
        );
        self.choose.set_sensitive(!folder.setting_up);
        self.bucket.set_visible(!folder.cloud);
        self.join.set_visible(folder.cloud);
        let waiting = |busy: &str, idle: &str| t(if folder.setting_up { busy } else { idle });
        self.connect
            .set_label(&waiting("setup.bucket.connecting", "setup.bucket.submit"));
        self.connect.set_sensitive(ready);
        self.continue_in_browser
            .set_label(&waiting("setup.join.waiting", "setup.join"));
        self.continue_in_browser.set_sensitive(ready);
        self.cancel.set_visible(folder.setting_up);
        self.open.set_sensitive(ready);
    }
}
