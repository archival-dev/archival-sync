use super::{button, label};
use crate::{
    app::Ctx,
    badges,
    copy::{self, t, tv},
    format,
};
use adw::prelude::*;
use archival_sync_app::{
    Billing, Event, Folder, Plan, Route, State, SyncPhase, SyncProgress, Synced,
};
use gtk::glib;
use std::{cell::RefCell, rc::Rc};

pub struct Settings {
    pub window: adw::Window,
    show_main: Rc<dyn Fn()>,
    folders: adw::PreferencesGroup,
    rows: RefCell<Vec<gtk::Widget>>,
    /// The row of each synced folder and its sync's progress, in the order of the state's
    /// folders.
    synced: RefCell<Vec<(adw::ActionRow, gtk::ProgressBar)>>,
    badges: adw::PreferencesGroup,
    plan: adw::PreferencesGroup,
    plan_name: adw::ActionRow,
    upgrade: gtk::Button,
    cancel: gtk::Button,
    bill: adw::ActionRow,
    standing: gtk::Label,
}

/// What to say about a folder's sync, and whether it is a failure; a retry running is not.
pub fn sync_status(synced: &Synced) -> Option<(String, bool)> {
    if synced.removed {
        Some((t("nav.removed"), true))
    } else if synced.syncing {
        let doing = synced
            .progress
            .as_ref()
            .map(|progress| sync_progress(progress).title);
        Some((doing.unwrap_or_else(|| t("nav.syncing")), false))
    } else if synced.error.is_some() {
        Some((t("nav.sync-failed"), true))
    } else {
        let at = format::time(synced.at_ms?);
        Some((tv("nav.synced", &[("time", &at)]), false))
    }
}

pub struct Shown {
    pub title: String,
    /// How much is done, of how much.
    pub detail: String,
    /// 0 to 1, where there is a total to measure against.
    pub fraction: Option<f64>,
}

pub fn sync_progress(progress: &SyncProgress) -> Shown {
    let title = t(match progress.phase {
        SyncPhase::Reading => "sync.reading",
        SyncPhase::Uploading => "sync.uploading",
        SyncPhase::Downloading => "sync.downloading",
        SyncPhase::Writing => "sync.writing",
    });
    let done = format::bytes(progress.bytes);
    let mut parts = Vec::new();
    match progress.total_bytes {
        Some(total) => parts.push(tv(
            "sync.bytes",
            &[("done", &done), ("total", &format::bytes(total))],
        )),
        None if progress.bytes > 0 => parts.push(tv("sync.bytes-so-far", &[("done", &done)])),
        None => {}
    }
    if let Some(total) = progress.total_files {
        let (files, total) = (progress.files.to_string(), total.to_string());
        parts.push(tv("sync.files", &[("done", &files), ("total", &total)]));
    }
    let fraction = match (progress.total_bytes, progress.total_files) {
        (Some(total), _) if total > 0 => Some(progress.bytes as f64 / total as f64),
        (_, Some(total)) if total > 0 => Some(progress.files as f64 / total as f64),
        _ => None,
    };
    Shown {
        title,
        detail: parts.join(" · "),
        fraction: fraction.map(|fraction| fraction.min(1.0)),
    }
}

/// Shows how far `progress` has got on `bar`, or that it is busy where that is not known.
pub fn show_progress(bar: &gtk::ProgressBar, progress: Option<&SyncProgress>) {
    bar.set_visible(progress.is_some());
    match progress.map(sync_progress).and_then(|shown| shown.fraction) {
        Some(fraction) => bar.set_fraction(fraction),
        None if progress.is_some() => bar.pulse(),
        None => {}
    }
}

/// Why a folder's last sync failed; being removed is its own explanation.
pub fn sync_reason(synced: &Synced) -> Option<&str> {
    synced.error.as_deref().filter(|_| !synced.removed)
}

impl Settings {
    pub fn new(
        ctx: &Ctx,
        back: impl Fn() -> Route + 'static,
        show_main: impl Fn() + 'static,
    ) -> Self {
        let folders = adw::PreferencesGroup::builder()
            .title(t("settings.folders.title"))
            .build();

        let plan = adw::PreferencesGroup::builder()
            .title(t("settings.plan.title"))
            .build();
        let plan_name = adw::ActionRow::builder().use_markup(false).build();
        let upgrade = button("settings.plan.upgrade", &["suggested-action"]);
        let cancel = button("settings.plan.cancel", &[]);
        plan_name.add_suffix(&upgrade);
        plan_name.add_suffix(&cancel);
        let bill = adw::ActionRow::builder().use_markup(false).build();
        let standing = label("", &["error"]);
        standing.set_wrap(true);
        standing.set_margin_top(12);
        plan.add(&plan_name);
        plan.add(&bill);
        plan.add(&standing);

        let badges = adw::PreferencesGroup::builder()
            .title(t("settings.badges.linux.title"))
            .description(t("settings.badges.linux.intro"))
            .build();
        let how = button("settings.badges.linux.open", &[]);
        badges.set_header_suffix(Some(&how));

        let page = adw::PreferencesPage::new();
        page.add(&folders);
        page.add(&plan);
        page.add(&badges);
        let view = adw::ToolbarView::builder().content(&page).build();
        view.add_top_bar(&adw::HeaderBar::new());
        let window = adw::Window::builder()
            .title(t("settings.title"))
            .default_width(560)
            .default_height(520)
            .content(&view)
            .build();

        let sending = ctx.clone();
        how.connect_clicked(move |_| sending.send(Event::OpenBadgeSettings));
        let subscribing = ctx.clone();
        upgrade.connect_clicked(move |_| subscribing.send(Event::Subscribe));
        let managing = ctx.clone();
        cancel.connect_clicked(move |_| managing.send(Event::ManageBilling));
        let going = ctx.clone();
        window.connect_close_request(move |_| {
            going.go(back());
            glib::Propagation::Stop
        });

        Settings {
            window,
            show_main: Rc::new(show_main),
            folders,
            rows: RefCell::default(),
            synced: RefCell::default(),
            badges,
            plan,
            plan_name,
            upgrade,
            cancel,
            bill,
            standing,
        }
    }

    fn fill_folders(&self, folder: &Folder, ctx: &Ctx) {
        let mut rows = self.rows.borrow_mut();
        for row in rows.drain(..) {
            self.folders.remove(&row);
        }
        let mut synced = self.synced.borrow_mut();
        synced.clear();
        if folder.folders.is_empty() {
            let empty = adw::ActionRow::builder()
                .title(t("settings.folders.empty"))
                .build();
            self.folders.add(&empty);
            rows.push(empty.upcast());
        }
        for summary in &folder.folders {
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&summary.path)
                .subtitle_lines(4)
                .activatable(true)
                .build();
            let (sending, path) = (ctx.clone(), summary.path.clone());
            let show_main = self.show_main.clone();
            row.connect_activated(move |_| {
                sending.send(Event::ShowFolder { path: path.clone() });
                show_main();
            });
            let progress = gtk::ProgressBar::builder()
                .valign(gtk::Align::Center)
                .width_request(120)
                .visible(false)
                .build();
            row.add_suffix(&progress);
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let remove = button("settings.folders.remove", &["destructive-action"]);
            let (sending, path) = (ctx.clone(), summary.path.clone());
            remove
                .connect_clicked(move |_| sending.send(Event::RemoveFolder { path: path.clone() }));
            row.add_suffix(&remove);
            self.folders.add(&row);
            rows.push(row.clone().upcast());
            synced.push((row, progress));
        }
        let add = adw::ActionRow::builder()
            .title(t("settings.folders.add"))
            .activatable(true)
            .build();
        add.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
        let going = ctx.clone();
        add.connect_activated(move |_| going.go(Route::Setup));
        self.folders.add(&add);
        rows.push(add.upcast());
    }

    fn fill_statuses(&self, folder: &Folder) {
        for (summary, (row, bar)) in folder.folders.iter().zip(self.synced.borrow().iter()) {
            let (mut status, failed) = sync_status(&summary.synced).unwrap_or_default();
            let progress = summary
                .synced
                .progress
                .as_ref()
                .filter(|_| summary.synced.syncing);
            if let Some(progress) = progress {
                status = [status, sync_progress(progress).detail].join(" · ");
            }
            show_progress(bar, progress);
            if summary.replaced > 0 {
                let count = summary.replaced.to_string();
                let replaced = tv("settings.folders.replaced", &[("count", &count)]);
                status = [status, replaced].join(" · ");
            }
            let reason = sync_reason(&summary.synced);
            if let Some(reason) = reason {
                status = [status.as_str(), reason].join("\n");
            }
            row.set_subtitle(&status);
            if failed {
                row.add_css_class("failed");
            } else {
                row.remove_css_class("failed");
            }
            row.set_tooltip_text(reason);
        }
    }

    fn fill_plan(&self, billing: &Billing) {
        let stored = format::bytes(billing.bytes);
        self.plan_name.set_title(&copy::plan(billing.plan));
        self.plan_name.set_subtitle(&match billing.plan {
            Plan::Free => {
                let limit = format::bytes(billing.free_bytes);
                tv(
                    "settings.plan.usage.free",
                    &[("stored", &stored), ("limit", &limit)],
                )
            }
            Plan::Paid => {
                let included = format::bytes(billing.included_bytes);
                tv(
                    "settings.plan.usage.paid",
                    &[("stored", &stored), ("included", &included)],
                )
            }
        });
        self.upgrade.set_visible(billing.plan == Plan::Free);
        self.cancel.set_visible(billing.plan == Plan::Paid);
        let total = format::money(billing.bill_cents);
        self.bill.set_visible(billing.plan == Plan::Paid);
        self.bill.set_title(&if billing.extra_blocks > 0 {
            let blocks = billing.extra_blocks.to_string();
            let size = format::bytes(billing.block_bytes);
            tv(
                "settings.plan.bill.extra",
                &[("total", &total), ("blocks", &blocks), ("size", &size)],
            )
        } else {
            tv("settings.plan.bill", &[("total", &total)])
        });
        let standing = copy::standing(billing.standing);
        self.standing.set_visible(standing.is_some());
        self.standing.set_label(&standing.unwrap_or_default());
    }

    pub fn render(&self, state: &State, old: &State, ctx: &Ctx) {
        let Some(folder) = &state.folder else {
            return;
        };
        let same = old.folder.as_ref().is_some_and(|old| {
            let paths = old.folders.iter().map(|summary| &summary.path);
            paths.eq(folder.folders.iter().map(|summary| &summary.path)) && old.path == folder.path
        });
        if !same || self.rows.borrow().is_empty() {
            self.fill_folders(folder, ctx);
        }
        self.fill_statuses(folder);
        self.plan.set_visible(folder.billing.is_some());
        if let Some(billing) = &folder.billing {
            self.fill_plan(billing);
        }
        self.badges.set_visible(folder.badges == Some(false));
        let shown = state.route == Route::Settings;
        if shown && !self.window.is_visible() {
            let on = badges::extension_installed();
            if folder.badges != Some(on) {
                ctx.send(Event::Badges { on });
            }
            self.window.present();
        } else if !shown {
            self.window.set_visible(false);
        }
    }
}
