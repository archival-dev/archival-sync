pub mod activity;
pub mod browser;
pub mod confirm;
pub mod graph;
pub mod revision;
pub mod settings;
pub mod setup;

use crate::{app::Ctx, copy::t};
use archival_sync_app::Route;
use gtk::prelude::*;

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    label.set_css_classes(classes);
    label
}

pub fn button(key: &str, classes: &[&str]) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(t(key))
        .valign(gtk::Align::Center)
        .build();
    button.set_css_classes(classes);
    button
}

pub fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn clear_list(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

pub fn parent_of(path: &str) -> String {
    path.rsplit_once('/')
        .map_or(String::new(), |(parent, _)| parent.to_string())
}

/// A link for the root and each folder on the way to `path`.
pub fn crumbs(
    container: &gtk::Box,
    root: &str,
    path: &str,
    ctx: &Ctx,
    route: impl Fn(String) -> Route + Clone + 'static,
) {
    clear(container);
    let mut to = String::new();
    let parts = path.split('/').filter(|part| !part.is_empty());
    for (index, name) in std::iter::once(root).chain(parts).enumerate() {
        if index > 0 {
            container.append(&label("/", &["dim-label"]));
            if index > 1 {
                to.push('/');
            }
            to.push_str(name);
        }
        let link = gtk::Button::builder().label(name).build();
        link.add_css_class("flat");
        let (ctx, to, route) = (ctx.clone(), to.clone(), route.clone());
        link.connect_clicked(move |_| ctx.go(route(to.clone())));
        container.append(&link);
    }
}
