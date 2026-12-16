use super::{button, clear_list, crumbs, label};
use crate::{
    app::Ctx,
    copy::{t, tv},
    format,
};
use adw::prelude::*;
use archival_sync_app::{At, Event, Route, State};

pub struct Browser {
    pub root: gtk::Box,
    crumbs: gtk::Box,
    at: gtk::Label,
    back: gtk::Button,
    entries: gtk::ListBox,
    empty: gtk::Label,
    ctx: Ctx,
}

fn place(state: &State) -> Option<(Option<String>, String)> {
    match &state.route {
        Route::Browser { commit, path } => Some((commit.clone(), path.clone())),
        _ => None,
    }
}

impl Browser {
    pub fn new(ctx: &Ctx) -> Self {
        let crumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        crumbs.set_hexpand(true);
        let at = label("", &["dim-label"]);
        let back = button("browser.back-to-main", &["flat"]);
        let history = button("browser.history", &[]);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        bar.append(&crumbs);
        bar.append(&at);
        bar.append(&back);
        bar.append(&history);

        let entries = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        entries.add_css_class("boxed-list");
        let empty = label(&t("browser.empty"), &["dim-label"]);

        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.set_margin_top(12);
        page.set_margin_bottom(24);
        page.set_margin_start(12);
        page.set_margin_end(12);
        page.append(&bar);
        page.append(&empty);
        page.append(&entries);
        let clamp = adw::Clamp::builder().maximum_size(900).child(&page).build();
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&clamp)
            .vexpand(true)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&scrolled);

        let going = ctx.clone();
        back.connect_clicked(move |_| {
            if let Some((_, path)) = place(&going.state.borrow()) {
                going.go(Route::Browser { commit: None, path });
            }
        });
        let going = ctx.clone();
        history.connect_clicked(move |_| {
            if let Some((_, path)) = place(&going.state.borrow()) {
                going.go(Route::Graph { path, node: None });
            }
        });

        Browser {
            root,
            crumbs,
            at,
            back,
            entries,
            empty,
            ctx: ctx.clone(),
        }
    }

    pub fn render(&self, state: &State, old: &State) {
        let Some((commit, path)) = place(state) else {
            return;
        };
        if state.route != old.route || self.crumbs.first_child().is_none() {
            let at = commit.clone();
            crumbs(
                &self.crumbs,
                &t("browser.root"),
                &path,
                &self.ctx,
                move |path| Route::Browser {
                    commit: at.clone(),
                    path,
                },
            );
        }
        self.back.set_visible(commit.is_some());
        self.at.set_label(&match &commit {
            Some(commit) => tv(
                "browser.at-commit",
                &[("commit", format::short_hash(commit))],
            ),
            None => t("browser.at-main"),
        });

        let listing = state
            .listing
            .as_ref()
            .filter(|listing| listing.path == path);
        self.empty
            .set_visible(listing.is_some_and(|listing| listing.entries.is_empty()));
        self.entries
            .set_visible(listing.is_some_and(|listing| !listing.entries.is_empty()));
        if state.listing == old.listing && state.route == old.route {
            return;
        }
        clear_list(&self.entries);
        let Some(listing) = listing else {
            return;
        };
        for entry in &listing.entries {
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .activatable(true)
                .build();
            let (ctx, to, commit) = (self.ctx.clone(), entry.path.clone(), commit.clone());
            if entry.syncing {
                row.add_suffix(&label(&t("browser.syncing"), &["caption", "dim-label"]));
            }
            match entry.size {
                None => {
                    row.set_title(&format!("{}/", entry.name));
                    row.connect_activated(move |_| {
                        ctx.go(Route::Browser {
                            commit: commit.clone(),
                            path: to.clone(),
                        });
                    });
                }
                Some(size) => {
                    row.set_title(&entry.name);
                    row.add_suffix(&label(&format::bytes(size), &["numeric", "dim-label"]));
                    if entry.deleted {
                        row.add_suffix(&label(&t("browser.purged"), &["caption", "accent"]));
                    } else if !listing.commit.is_empty() {
                        let download = button("browser.download", &[]);
                        let (sending, path, at) = (ctx.clone(), to.clone(), listing.commit.clone());
                        download.connect_clicked(move |_| {
                            let (path, at) = (path.clone(), At::Commit(at.clone()));
                            sending.send(Event::Download { path, size, at });
                        });
                        row.add_suffix(&download);
                    }
                    row.connect_activated(move |_| {
                        ctx.go(Route::Graph {
                            path: to.clone(),
                            node: None,
                        });
                    });
                }
            }
            self.entries.append(&row);
        }
    }
}
