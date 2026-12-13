use super::{button, clear, crumbs, label, parent_of, revision::Revision};
use crate::{
    app::Ctx,
    copy::{self, t, tv},
    format,
    lanes::{self, End, Half, Stroke},
};
use adw::prelude::*;
use archival_sync::ui::{Graph, Node};
use archival_sync_app::{Event, Route, State};
use gtk::{cairo, gdk, gio, glib, pango};
use std::f64::consts::TAU;

const LANE: f64 = 20.0;
const COLORS: [(f64, f64, f64); 7] = [
    (0.996, 0.514, 0.0),
    (0.098, 0.635, 0.541),
    (0.0, 0.839, 0.463),
    (0.910, 0.475, 0.976),
    (0.133, 0.827, 0.933),
    (1.0, 0.749, 0.0),
    (0.984, 0.443, 0.522),
];

struct Line {
    node: Node,
    lanes: lanes::Row,
    width: i32,
    band: bool,
    folder: bool,
    checked_out: bool,
}

pub struct GraphView {
    pub root: adw::OverlaySplitView,
    crumbs: gtk::Box,
    delete: gtk::Button,
    legend: gtk::Box,
    empty: gtk::Label,
    rows: gio::ListStore,
    selection: gtk::SingleSelection,
    revision: Revision,
    ctx: Ctx,
}

fn place(state: &State) -> Option<(String, Option<String>)> {
    match &state.route {
        Route::Graph { path, node } => Some((path.clone(), node.clone())),
        _ => None,
    }
}

/// The folder a graph's files are browsed in: itself, or a file's parent.
pub fn folder_of(graph: Option<&Graph>, path: &str) -> String {
    match graph {
        Some(graph) if !graph.folder => parent_of(path),
        _ => path.to_string(),
    }
}

fn color(cr: &cairo::Context, lane: u32, foreground: &gdk::RGBA) {
    match lane.checked_sub(1) {
        None => cr.set_source_rgba(
            foreground.red().into(),
            foreground.green().into(),
            foreground.blue().into(),
            foreground.alpha().into(),
        ),
        Some(index) => {
            let (r, g, b) = COLORS[index as usize % COLORS.len()];
            cr.set_source_rgb(r, g, b);
        }
    }
}

fn draw(cr: &cairo::Context, height: f64, row: &lanes::Row, foreground: &gdk::RGBA) {
    let x = |lane: u32| LANE / 2.0 + f64::from(lane) * LANE;
    let center = height / 2.0;
    let y = |end: End| match end {
        End::Top => 0.0,
        End::Center => center,
        End::Bottom => height,
    };
    cr.set_line_width(1.5);
    for stroke in &row.strokes {
        match *stroke {
            Stroke::Line {
                lane,
                from,
                to,
                color: lane_color,
            } => {
                color(cr, lane_color, foreground);
                cr.move_to(x(lane), y(from));
                cr.line_to(x(lane), y(to));
            }
            Stroke::Bend {
                from,
                to,
                half,
                color: lane_color,
            } => {
                color(cr, lane_color, foreground);
                let top = match half {
                    Half::Leaving => center,
                    Half::Arriving => center - height,
                };
                cr.move_to(x(from), top);
                let middle = top + height / 2.0;
                cr.curve_to(x(from), middle, x(to), middle, x(to), top + height);
            }
        }
        let _ = cr.stroke();
    }

    let dot = row.dot;
    let radius = if dot.head { 6.0 } else { 4.5 };
    cr.arc(x(dot.lane), center, radius, 0.0, TAU);
    if dot.tip || dot.detached {
        cr.set_operator(cairo::Operator::Clear);
        let _ = cr.fill_preserve();
        cr.set_operator(cairo::Operator::Over);
        if dot.detached {
            cr.set_dash(&[2.0, 2.0], 0.0);
        }
        color(cr, dot.lane, foreground);
        let _ = cr.stroke();
    } else {
        color(cr, dot.lane, foreground);
        let _ = cr.fill();
    }
}

fn cell(width_chars: i32, classes: &[&str]) -> gtk::Label {
    let cell = label("", classes);
    cell.set_ellipsize(pango::EllipsizeMode::End);
    cell.set_width_chars(width_chars);
    cell.set_max_width_chars(width_chars);
    cell
}

fn factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.add_css_class("graph-row");
        let lanes = gtk::DrawingArea::new();
        lanes.set_content_height(36);
        lanes.set_margin_start(6);
        row.append(&lanes);
        row.append(&cell(22, &["numeric", "dim-label"]));
        row.append(&cell(14, &["heading"]));
        row.append(&cell(12, &[]));
        row.append(&cell(9, &["dim-label"]));
        row.append(&cell(9, &["numeric"]));
        let badges = label("", &["caption", "accent"]);
        badges.set_hexpand(true);
        badges.set_margin_end(12);
        row.append(&badges);
        item.downcast_ref::<gtk::ListItem>()
            .unwrap()
            .set_child(Some(&row));
    });
    factory.connect_bind(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let (Some(row), Some(line)) = (
            item.child(),
            item.item().and_downcast::<glib::BoxedAnyObject>(),
        ) else {
            return;
        };
        let line = line.borrow::<Line>();
        if line.band {
            row.add_css_class("band");
        } else {
            row.remove_css_class("band");
        }
        let mut cells = Vec::new();
        let mut next = row.first_child();
        while let Some(child) = next {
            next = child.next_sibling();
            cells.push(child);
        }
        let lanes = cells[0].downcast_ref::<gtk::DrawingArea>().unwrap();
        lanes.set_content_width(line.width);
        let strokes = line.lanes.clone();
        lanes.set_draw_func(move |area, cr, _, height| {
            draw(cr, f64::from(height), &strokes, &area.color());
        });

        let node = &line.node;
        let detail = match (line.folder, node.size) {
            (true, _) => tv("graph.row.files", &[("count", &node.paths.to_string())]),
            (false, Some(size)) => format::bytes(size),
            (false, None) => t("graph.row.deleted"),
        };
        let mut badges = Vec::new();
        for (shown, key) in [
            (node.head, "graph.badge.head"),
            (node.tip, "graph.badge.unmerged"),
            (node.detached, "graph.badge.detached"),
            (line.checked_out, "graph.badge.checked-out"),
            (node.deleted, "graph.badge.purged"),
        ] {
            if shown {
                badges.push(t(key));
            }
        }
        let texts = [
            format::time(node.time_ms),
            node.machine.clone(),
            node.user.clone(),
            copy::kind(node.kind),
            detail,
            badges.join(" · "),
        ];
        for (cell, text) in cells[1..].iter().zip(texts) {
            cell.downcast_ref::<gtk::Label>().unwrap().set_label(&text);
        }
    });
    factory
}

impl GraphView {
    pub fn new(ctx: &Ctx) -> Self {
        let crumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        crumbs.set_hexpand(true);
        let browse = button("graph.browse", &[]);
        let delete = button("revision.delete-history", &["destructive-action"]);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        bar.append(&crumbs);
        bar.append(&browse);
        bar.append(&delete);
        let legend = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        let empty = label(&t("graph.empty"), &["dim-label"]);

        let rows = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::builder()
            .model(&rows)
            .autoselect(false)
            .can_unselect(true)
            .build();
        let list = gtk::ListView::builder()
            .model(&selection)
            .factory(&factory())
            .single_click_activate(true)
            .build();
        list.add_css_class("graph-rows");
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&list)
            .vexpand(true)
            .build();

        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let top = gtk::Box::new(gtk::Orientation::Vertical, 12);
        top.set_margin_top(12);
        top.set_margin_start(12);
        top.set_margin_end(12);
        top.append(&bar);
        top.append(&legend);
        top.append(&empty);
        page.append(&top);
        page.append(&scrolled);

        let revision = Revision::new(ctx);
        let root = adw::OverlaySplitView::builder()
            .content(&page)
            .sidebar(&revision.root)
            .sidebar_position(gtk::PackType::End)
            .show_sidebar(false)
            .min_sidebar_width(300.0)
            .build();

        let going = ctx.clone();
        browse.connect_clicked(move |_| {
            let state = going.state.borrow();
            if let Some((path, _)) = place(&state) {
                let path = folder_of(state.graph.as_ref(), &path);
                going.go(Route::Browser { commit: None, path });
            }
        });
        let deleting = ctx.clone();
        delete.connect_clicked(move |_| {
            if let Some((path, _)) = place(&deleting.state.borrow()) {
                deleting.send(Event::DeleteWithHistory { path });
            }
        });
        let going = ctx.clone();
        list.connect_activate(move |_, position| {
            let state = going.state.borrow();
            let node = state
                .graph
                .as_ref()
                .and_then(|graph| graph.nodes.get(position as usize));
            if let (Some((path, _)), Some(node)) = (place(&state), node) {
                going.go(Route::Graph {
                    path,
                    node: Some(node.id.clone()),
                });
            }
        });
        let going = ctx.clone();
        root.connect_show_sidebar_notify(move |split| {
            let place = place(&going.state.borrow());
            if let (false, Some((path, Some(_)))) = (split.shows_sidebar(), place) {
                going.go(Route::Graph { path, node: None });
            }
        });

        GraphView {
            root,
            crumbs,
            delete,
            legend,
            empty,
            rows,
            selection,
            revision,
            ctx: ctx.clone(),
        }
    }

    pub fn render(&self, state: &State, old: &State) {
        let Some((path, selected)) = place(state) else {
            return;
        };
        if state.route != old.route || self.crumbs.first_child().is_none() {
            crumbs(&self.crumbs, &t("graph.root"), &path, &self.ctx, |path| {
                Route::Graph { path, node: None }
            });
        }
        let graph = state.graph.as_ref().filter(|graph| graph.path == path);
        self.empty
            .set_visible(graph.is_some_and(|graph| graph.nodes.is_empty()));
        let deletable = graph.is_some_and(|graph| {
            !graph.path.is_empty() && graph.nodes.iter().any(|node| !node.deleted)
        });
        self.delete
            .set_visible(state.owner && !state.read_only && deletable);
        self.delete.set_sensitive(state.working.is_none());

        let drawn = old.graph.as_ref().filter(|graph| graph.path == path);
        if graph != drawn || state.pins != old.pins || graph.is_none() {
            self.fill(graph, state);
        }
        let position = graph
            .zip(selected.as_ref())
            .and_then(|(graph, id)| graph.nodes.iter().position(|node| &node.id == id));
        let position = position.map_or(gtk::INVALID_LIST_POSITION, |at| at as u32);
        if self.selection.selected() != position {
            self.selection.set_selected(position);
        }
        self.revision.render(state);
        self.root
            .set_show_sidebar(position != gtk::INVALID_LIST_POSITION);
    }

    fn fill(&self, graph: Option<&Graph>, state: &State) {
        clear(&self.legend);
        self.rows.remove_all();
        let Some(graph) = graph else {
            return;
        };
        for (lane, name) in graph.lanes.iter().enumerate() {
            let dot = match lane.checked_sub(1) {
                None => "●".to_string(),
                Some(index) => {
                    let (r, g, b) = COLORS[index % COLORS.len()];
                    let hex = |part: f64| (part * 255.0).round() as u8;
                    format!(
                        "<span foreground=\"#{:02x}{:02x}{:02x}\">●</span>",
                        hex(r),
                        hex(g),
                        hex(b)
                    )
                }
            };
            let entry = label("", &["caption"]);
            entry.set_markup(&format!("{dot} {}", glib::markup_escape_text(name)));
            self.legend.append(&entry);
        }

        let pinned = state.pins.as_ref().and_then(|pins| pins.get(&graph.path));
        let width = (graph.lanes.len().max(1) as f64 * LANE) as i32;
        let mut band = false;
        let mut session = None;
        let lines = lanes::rows(graph)
            .into_iter()
            .zip(&graph.nodes)
            .map(|(lanes, node)| {
                if session.is_some_and(|last| last != &node.session) {
                    band = !band;
                }
                session = Some(&node.session);
                glib::BoxedAnyObject::new(Line {
                    node: node.clone(),
                    lanes,
                    width,
                    band,
                    folder: graph.folder,
                    checked_out: !graph.folder && pinned == Some(&node.id),
                })
            });
        self.rows.extend_from_slice(&lines.collect::<Vec<_>>());
    }
}
