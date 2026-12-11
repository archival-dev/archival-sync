use super::{button, label};
use crate::{
    app::Ctx,
    copy::{self, t, tv},
    format,
};
use adw::prelude::*;
use archival_sync_app::{Billing, Event, Folder, Plan, Route, State, Synced};
use gtk::glib;
use std::cell::RefCell;

pub struct Settings {
    pub window: adw::Window,
    folders: adw::PreferencesGroup,
    rows: RefCell<Vec<gtk::Widget>>,
    plan: adw::PreferencesGroup,
    plan_name: adw::ActionRow,
    bill: adw::ActionRow,
    standing: gtk::Label,
}

/// What to say about a folder's last sync, and whether it is a failure.
pub fn sync_status(synced: &Synced) -> Option<(String, bool)> {
    if synced.removed {
        Some((t("nav.removed"), true))
    } else if synced.error.is_some() {
        Some((t("nav.sync-failed"), true))
    } else {
        let at = format::time(synced.at_ms?);
        Some((tv("nav.synced", &[("time", &at)]), false))
    }
}

impl Settings {
    pub fn new(ctx: &Ctx, back: impl Fn() -> Route + 'static) -> Self {
        let folders = adw::PreferencesGroup::builder()
            .title(t("settings.folders.title"))
            .build();
        let add = button("settings.folders.add", &["flat"]);
        folders.set_header_suffix(Some(&add));

        let plan = adw::PreferencesGroup::builder()
            .title(t("settings.plan.title"))
            .build();
        let plan_name = adw::ActionRow::builder().use_markup(false).build();
        let bill = adw::ActionRow::builder().use_markup(false).build();
        let standing = label("", &["error"]);
        standing.set_wrap(true);
        standing.set_margin_top(12);
        plan.add(&plan_name);
        plan.add(&bill);
        plan.add(&standing);

        let page = adw::PreferencesPage::new();
        page.add(&folders);
        page.add(&plan);
        let view = adw::ToolbarView::builder().content(&page).build();
        view.add_top_bar(&adw::HeaderBar::new());
        let window = adw::Window::builder()
            .title(t("settings.title"))
            .default_width(560)
            .default_height(520)
            .content(&view)
            .build();

        let going = ctx.clone();
        add.connect_clicked(move |_| going.go(Route::Setup));
        let going = ctx.clone();
        window.connect_close_request(move |_| {
            going.go(back());
            glib::Propagation::Stop
        });

        Settings {
            window,
            folders,
            rows: RefCell::default(),
            plan,
            plan_name,
            bill,
            standing,
        }
    }

    fn fill_folders(&self, folder: &Folder, ctx: &Ctx) {
        let mut rows = self.rows.borrow_mut();
        for row in rows.drain(..) {
            self.folders.remove(&row);
        }
        if folder.folders.is_empty() {
            let empty = adw::ActionRow::builder()
                .title(t("settings.folders.empty"))
                .build();
            self.folders.add(&empty);
            rows.push(empty.upcast());
        }
        for summary in &folder.folders {
            let mut status = sync_status(&summary.synced)
                .map(|(text, _)| text)
                .unwrap_or_default();
            if summary.replaced > 0 {
                let count = summary.replaced.to_string();
                let replaced = tv("settings.folders.replaced", &[("count", &count)]);
                status = [status, replaced].join(" · ");
            }
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&summary.path)
                .subtitle(status)
                .build();
            if folder.path.as_ref() == Some(&summary.path) {
                row.add_suffix(&label(&t("settings.folders.shown"), &["dim-label"]));
            } else {
                let show = button("settings.folders.show", &[]);
                let (sending, path) = (ctx.clone(), summary.path.clone());
                show.connect_clicked(move |_| {
                    sending.send(Event::ShowFolder { path: path.clone() })
                });
                row.add_suffix(&show);
            }
            let remove = button("settings.folders.remove", &["destructive-action"]);
            let (sending, path) = (ctx.clone(), summary.path.clone());
            remove
                .connect_clicked(move |_| sending.send(Event::RemoveFolder { path: path.clone() }));
            row.add_suffix(&remove);
            self.folders.add(&row);
            rows.push(row.upcast());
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
        let drawn = old.folder.as_ref();
        let same =
            drawn.is_some_and(|old| old.folders == folder.folders && old.path == folder.path);
        if !same || self.rows.borrow().is_empty() {
            self.fill_folders(folder, ctx);
        }
        self.plan.set_visible(folder.billing.is_some());
        if let Some(billing) = &folder.billing {
            self.fill_plan(billing);
        }
        let shown = state.route == Route::Settings;
        if shown && !self.window.is_visible() {
            self.window.present();
        } else if !shown {
            self.window.set_visible(false);
        }
    }
}
