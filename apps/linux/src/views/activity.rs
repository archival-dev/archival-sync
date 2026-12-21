use super::{clear, label};
use crate::{
    app::Ctx,
    copy::{self, t, tv},
    format,
};
use adw::prelude::*;
use archival_sync::ui::Session;
use archival_sync_app::{Route, State};
use gtk::glib;

pub struct Activity {
    pub root: gtk::ScrolledWindow,
    sessions: gtk::Box,
    empty: gtk::Label,
    ctx: Ctx,
}

impl Activity {
    pub fn new(ctx: &Ctx) -> Self {
        let sessions = gtk::Box::new(gtk::Orientation::Vertical, 24);
        let empty = label(&t("activity.empty"), &["dim-label"]);
        empty.set_wrap(true);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 24);
        page.set_margin_top(24);
        page.set_margin_bottom(24);
        page.set_margin_start(12);
        page.set_margin_end(12);
        page.append(&empty);
        page.append(&sessions);
        let clamp = adw::Clamp::builder().maximum_size(900).child(&page).build();
        let root = gtk::ScrolledWindow::builder().child(&clamp).build();
        Activity {
            root,
            sessions,
            empty,
            ctx: ctx.clone(),
        }
    }

    fn session(&self, session: &Session) -> adw::PreferencesGroup {
        let count = session.change_count.to_string();
        let summary = [
            format::span(session.first_ms, session.last_ms),
            tv("activity.session.changes", &[("count", &count)]),
            tv(
                "activity.session.added",
                &[("size", &format::bytes(session.new_bytes))],
            ),
        ];
        let title = format!("{} · {}", session.machine, session.user);
        let group = adw::PreferencesGroup::builder()
            .title(glib::markup_escape_text(&title))
            .description(glib::markup_escape_text(&summary.join(" · ")))
            .build();
        for change in session.changes.iter().rev() {
            let subtitle = format!(
                "{} · {}",
                copy::kind(change.kind),
                format::time(change.time_ms)
            );
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&change.path)
                .subtitle(subtitle)
                .activatable(true)
                .build();
            if change.deleted {
                row.add_suffix(&label(&t("activity.change.purged"), &["caption", "accent"]));
            } else {
                if change.new_bytes > 0 {
                    let added = tv(
                        "activity.change.added",
                        &[("size", &format::bytes(change.new_bytes))],
                    );
                    row.add_suffix(&label(&added, &["dim-label", "numeric"]));
                }
                let size = change
                    .size
                    .map_or_else(|| t("activity.change.deleted"), format::bytes);
                row.add_suffix(&label(&size, &["numeric"]));
            }
            let (ctx, path, rev) = (self.ctx.clone(), change.path.clone(), change.rev.clone());
            row.connect_activated(move |_| {
                ctx.go(Route::Graph {
                    path: path.clone(),
                    node: Some(rev.clone()),
                });
            });
            group.add(&row);
        }
        if session.earlier > 0 {
            let earlier = tv(
                "activity.session.earlier",
                &[("count", &session.earlier.to_string())],
            );
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&earlier)
                .build();
            row.add_css_class("dim-label");
            group.add(&row);
        }
        group
    }

    pub fn render(&self, state: &State, old: &State) {
        self.empty
            .set_visible(state.sessions.as_ref().is_some_and(Vec::is_empty));
        if state.sessions == old.sessions && self.sessions.first_child().is_some() {
            return;
        }
        clear(&self.sessions);
        for session in state.sessions.iter().flatten() {
            self.sessions.append(&self.session(session));
        }
    }
}
