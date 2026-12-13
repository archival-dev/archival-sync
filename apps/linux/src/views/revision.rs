use super::{button, graph::folder_of, label};
use crate::{
    app::Ctx,
    copy::{self, t, tv},
    format,
};
use adw::prelude::*;
use archival_sync::ui::{Graph, Node};
use archival_sync_app::{At, Event, Route, State};

pub struct Revision {
    pub root: gtk::ScrolledWindow,
    facts: [adw::ActionRow; 7],
    purged: gtk::Label,
    download: gtk::Button,
    check_out: gtk::Button,
    return_to_main: gtk::Button,
    promote: gtk::Button,
    reset: gtk::Button,
    reset_folder: gtk::Button,
    actions: gtk::Box,
}

/// The graph on screen and the node selected in it.
fn selected(state: &State) -> Option<(&Graph, &Node)> {
    let Route::Graph {
        path,
        node: Some(id),
    } = &state.route
    else {
        return None;
    };
    let graph = state.graph.as_ref().filter(|graph| &graph.path == path)?;
    Some((graph, graph.nodes.iter().find(|node| &node.id == id)?))
}

fn action(
    ctx: &Ctx,
    actions: &gtk::Box,
    key: &str,
    classes: &[&str],
    event: fn(&Graph, &Node) -> Event,
) -> gtk::Button {
    let action = button(key, classes);
    let ctx = ctx.clone();
    action.connect_clicked(move |_| {
        let event = selected(&ctx.state.borrow()).map(|(graph, node)| event(graph, node));
        if let Some(event) = event {
            ctx.send(event);
        }
    });
    actions.append(&action);
    action
}

impl Revision {
    pub fn new(ctx: &Ctx) -> Self {
        let close = button("revision.close", &["flat"]);
        let group = adw::PreferencesGroup::builder()
            .title(t("revision.title"))
            .build();
        group.set_header_suffix(Some(&close));
        let facts = [
            "revision.path",
            "revision.id",
            "revision.time",
            "revision.machine",
            "revision.user",
            "revision.kind",
            "revision.size",
        ]
        .map(|key| {
            let fact = adw::ActionRow::builder()
                .use_markup(false)
                .title(t(key))
                .build();
            fact.add_css_class("property");
            fact.set_subtitle_selectable(true);
            group.add(&fact);
            fact
        });

        let purged = label(&t("revision.purged"), &["dim-label"]);
        purged.set_wrap(true);
        let actions = gtk::Box::new(gtk::Orientation::Vertical, 8);
        fn path(graph: &Graph) -> String {
            graph.path.clone()
        }
        let download = action(ctx, &actions, "revision.download", &[], |graph, node| {
            let at = At::Rev(node.id.clone());
            Event::Download {
                path: path(graph),
                size: node.size.unwrap_or(0),
                at,
            }
        });
        let browse = action(ctx, &actions, "revision.browse", &[], |graph, node| {
            let path = folder_of(Some(graph), &graph.path);
            Event::Navigate(Route::Browser {
                commit: Some(node.commit.clone()),
                path,
            })
        });
        browse.set_visible(true);
        let check_out = action(ctx, &actions, "revision.check-out", &[], |graph, node| {
            Event::CheckOut {
                path: path(graph),
                rev: node.id.clone(),
            }
        });
        let return_to_main = action(ctx, &actions, "revision.return", &[], |graph, _| {
            Event::ReturnToMain { path: path(graph) }
        });
        let promote = action(
            ctx,
            &actions,
            "revision.promote",
            &["suggested-action"],
            |graph, node| Event::Promote {
                path: path(graph),
                rev: node.id.clone(),
            },
        );
        let danger = ["destructive-action"];
        let reset = action(ctx, &actions, "revision.reset", &danger, |graph, node| {
            Event::Reset {
                path: path(graph),
                rev: node.id.clone(),
            }
        });
        let reset_folder = action(
            ctx,
            &actions,
            "revision.reset-folder",
            &danger,
            |graph, node| Event::ResetFolder {
                path: path(graph),
                commit: node.commit.clone(),
            },
        );

        let closing = ctx.clone();
        close.connect_clicked(move |_| {
            let route = closing.state.borrow().route.clone();
            if let Route::Graph { path, .. } = route {
                closing.go(Route::Graph { path, node: None });
            }
        });

        let panel = gtk::Box::new(gtk::Orientation::Vertical, 18);
        panel.set_margin_top(12);
        panel.set_margin_bottom(12);
        panel.set_margin_start(12);
        panel.set_margin_end(12);
        panel.append(&group);
        panel.append(&purged);
        panel.append(&actions);
        let root = gtk::ScrolledWindow::builder()
            .child(&panel)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        Revision {
            root,
            facts,
            purged,
            download,
            check_out,
            return_to_main,
            promote,
            reset,
            reset_folder,
            actions,
        }
    }

    pub fn render(&self, state: &State) {
        let Some((graph, node)) = selected(state) else {
            return;
        };
        let size = match (graph.folder, node.size) {
            (true, _) => tv("revision.files", &[("count", &node.paths.to_string())]),
            (false, Some(size)) => format::bytes(size),
            (false, None) => t("revision.deleted"),
        };
        let path = if graph.path.is_empty() {
            t("graph.root")
        } else {
            graph.path.clone()
        };
        let values = [
            path,
            format::short_hash(&node.id).to_string(),
            format::time(node.time_ms),
            node.machine.clone(),
            node.user.clone(),
            copy::kind(node.kind),
            size,
        ];
        for (fact, value) in self.facts.iter().zip(values) {
            fact.set_subtitle(&value);
        }

        let file = !graph.folder;
        let kept = !node.deleted;
        let pin = state.pins.as_ref().map(|pins| pins.get(&graph.path));
        let writable = !state.read_only;
        self.purged.set_visible(node.deleted);
        self.download
            .set_visible(kept && file && node.size.is_some());
        let held_here = pin.flatten() == Some(&node.id);
        self.check_out
            .set_visible(kept && file && pin.is_some() && node.size.is_some() && !held_here);
        self.return_to_main.set_visible(pin.flatten().is_some());
        self.promote
            .set_visible(kept && writable && file && node.tip);
        self.reset
            .set_visible(kept && writable && file && node.on_main && !node.head);
        self.reset_folder
            .set_visible(kept && writable && graph.folder && node.row > 0);
        self.actions.set_sensitive(state.working.is_none());
    }
}
