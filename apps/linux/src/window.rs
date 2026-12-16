use crate::{
    app::{action, Ctx},
    copy::{self, t, tv},
    views::{
        activity::Activity,
        browser::Browser,
        button, clear_list,
        confirm::Confirm,
        graph::GraphView,
        label,
        settings::{show_progress, sync_progress, sync_reason, sync_status, Settings},
        setup::Setup,
    },
};
use adw::prelude::*;
use archival_sync_app::{Connection, Event, Replaced, Route, State, Synced};
use gtk::{gio, glib};
use std::{cell::RefCell, rc::Rc};

type Tab = (&'static str, fn() -> Route);

pub struct Ui {
    pub ctx: Ctx,
    pub window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    tabs: gtk::Box,
    tab: [gtk::ToggleButton; 3],
    busy: gtk::Spinner,
    failed: SyncProblem,
    show_deleted: gio::SimpleAction,
    progress: gtk::ProgressBar,
    syncing: SyncBar,
    notice: adw::Banner,
    replaced: gtk::ListBox,
    pages: gtk::Stack,
    setup: Setup,
    activity: Activity,
    browser: Browser,
    graph: GraphView,
    confirm: Confirm,
    settings: Settings,
    /// The route to return to when the Settings window closes.
    back: Rc<RefCell<Route>>,
}

/// How far the folder shown's running sync has got, along the window's foot.
struct SyncBar {
    root: gtk::Box,
    bar: gtk::ProgressBar,
    title: gtk::Label,
    detail: gtk::Label,
    path: gtk::Label,
}

impl SyncBar {
    fn new() -> Self {
        let bar = gtk::ProgressBar::new();
        let title = label("", &[]);
        let detail = label("", &["numeric", "dim-label"]);
        detail.set_hexpand(true);
        detail.set_xalign(1.0);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.append(&title);
        line.append(&detail);
        let path = label("", &["caption", "dim-label"]);
        path.set_xalign(0.0);
        path.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(10)
            .margin_bottom(10)
            .margin_start(16)
            .margin_end(16)
            .visible(false)
            .build();
        root.append(&bar);
        root.append(&line);
        root.append(&path);
        SyncBar {
            root,
            bar,
            title,
            detail,
            path,
        }
    }

    fn render(&self, synced: Option<&Synced>) {
        let progress = synced
            .filter(|synced| synced.syncing)
            .and_then(|synced| synced.progress.as_ref());
        self.root.set_visible(progress.is_some());
        show_progress(&self.bar, progress);
        let Some(progress) = progress else {
            return;
        };
        let shown = sync_progress(progress);
        self.title.set_label(&shown.title);
        self.detail.set_label(&shown.detail);
        self.path
            .set_label(progress.path.as_deref().unwrap_or_default());
        self.path.set_visible(progress.path.is_some());
    }
}

/// The header's warning that the folder shown last failed to sync, opening why and a retry. It
/// stays while a retry runs, so its popover stays open to show how the retry went.
struct SyncProblem {
    button: gtk::MenuButton,
    title: gtk::Label,
    reason: gtk::Label,
    retry: gtk::Button,
    retrying: gtk::Spinner,
}

impl SyncProblem {
    fn new(ctx: &Ctx) -> Self {
        let title = label("", &["heading"]);
        let reason = label("", &["dim-label"]);
        reason.set_wrap(true);
        reason.set_max_width_chars(40);
        let retry = button("nav.sync-now", &[]);
        let retrying = gtk::Spinner::new();
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_halign(gtk::Align::End);
        actions.append(&retrying);
        actions.append(&retry);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.set_margin_top(6);
        body.set_margin_bottom(6);
        body.set_margin_start(6);
        body.set_margin_end(6);
        body.append(&title);
        body.append(&reason);
        body.append(&actions);
        let button = gtk::MenuButton::builder()
            .icon_name("dialog-warning-symbolic")
            .popover(&gtk::Popover::builder().child(&body).build())
            .visible(false)
            .build();
        button.add_css_class("error");
        let sending = ctx.clone();
        retry.connect_clicked(move |_| sending.send(Event::SyncNow));
        SyncProblem {
            button,
            title,
            reason,
            retry,
            retrying,
        }
    }

    fn render(&self, synced: Option<&Synced>) {
        let Some(synced) = synced.filter(|synced| synced.removed || synced.error.is_some()) else {
            self.button.popdown();
            self.button.set_visible(false);
            return;
        };
        let (status, _) = sync_status(synced).unwrap_or_default();
        let reason = sync_reason(synced);
        self.button.set_visible(true);
        self.button
            .set_tooltip_text(Some(reason.unwrap_or(&status)));
        self.title.set_label(&status);
        self.reason.set_label(reason.unwrap_or_default());
        self.reason.set_visible(reason.is_some());
        self.retry.set_visible(!synced.removed);
        self.retry.set_sensitive(!synced.syncing);
        self.retrying.set_visible(synced.syncing);
        self.retrying.set_spinning(synced.syncing);
    }
}

fn menu() -> gio::Menu {
    let shown = gio::MenuItem::new(
        Some(&t("browser.show-deleted")),
        Some(&action("show-deleted")),
    );
    shown.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    let view = gio::Menu::new();
    view.append_item(&shown);
    let app = gio::Menu::new();
    app.append(Some(&t("nav.settings")), Some(&action("settings")));
    app.append(Some(&t("tray.quit")), Some(&action("quit")));
    let menu = gio::Menu::new();
    menu.append_section(None, &view);
    menu.append_section(None, &app);
    menu
}

impl Ui {
    pub fn new(app: &adw::Application, ctx: Ctx) -> Self {
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tabs.add_css_class("linked");
        let routes: [Tab; 3] = [
            ("nav.activity", || Route::Activity),
            ("nav.browser", || Route::Browser {
                commit: None,
                path: String::new(),
            }),
            ("nav.graph", || Route::Graph {
                path: String::new(),
                node: None,
            }),
        ];
        let tab = routes.map(|(key, route)| {
            let tab = gtk::ToggleButton::with_label(&t(key));
            let going = ctx.clone();
            tab.connect_clicked(move |_| going.go(route()));
            tabs.append(&tab);
            tab
        });
        tab[1].set_group(Some(&tab[0]));
        tab[2].set_group(Some(&tab[0]));

        let title = adw::WindowTitle::new(&t("app.title"), "");
        let busy = gtk::Spinner::new();
        let failed = SyncProblem::new(&ctx);
        let show_deleted =
            gio::SimpleAction::new_stateful("show-deleted", None, &false.to_variant());
        show_deleted.set_enabled(false);
        let showing = ctx.clone();
        show_deleted.connect_activate(move |_, _| {
            let on = !showing.state.borrow().show_deleted;
            showing.send(Event::ShowDeleted { on });
        });
        app.add_action(&show_deleted);
        let more = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu())
            .primary(true)
            .build();
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_start(&tabs);
        header.pack_end(&more);
        header.pack_end(&failed.button);
        header.pack_end(&busy);

        let progress = gtk::ProgressBar::new();
        progress.add_css_class("osd");

        let notice = adw::Banner::builder()
            .button_label(t("notice.dismiss"))
            .build();
        let dismissing = ctx.clone();
        notice.connect_button_clicked(move |_| dismissing.send(Event::DismissNotice));
        let replaced = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        replaced.add_css_class("replaced");

        let setup = Setup::new(&ctx);
        let activity = Activity::new(&ctx);
        let browser = Browser::new(&ctx);
        let graph = GraphView::new(&ctx);
        let pages = gtk::Stack::new();
        pages.add_named(&setup.root, Some("setup"));
        pages.add_named(&activity.root, Some("activity"));
        pages.add_named(&browser.root, Some("browser"));
        pages.add_named(&graph.root, Some("graph"));

        let syncing = SyncBar::new();
        let view = adw::ToolbarView::builder().content(&pages).build();
        view.add_top_bar(&header);
        view.add_top_bar(&progress);
        view.add_top_bar(&notice);
        view.add_top_bar(&replaced);
        view.add_bottom_bar(&syncing.root);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(t("app.title"))
            .default_width(1100)
            .default_height(760)
            .width_request(360)
            .height_request(400)
            .content(&view)
            .build();
        window.connect_close_request(|window| {
            window.set_visible(false);
            glib::Propagation::Stop
        });
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            860.0,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&graph.root, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(narrow);

        let back: Rc<RefCell<Route>> = Rc::default();
        let returning = back.clone();
        let presenting = window.clone();
        let settings = Settings::new(
            &ctx,
            move || returning.borrow().clone(),
            move || presenting.present(),
        );
        let confirm = Confirm::new(&ctx);

        Ui {
            ctx,
            window,
            title,
            tabs,
            tab,
            busy,
            failed,
            show_deleted,
            progress,
            syncing,
            notice,
            replaced,
            pages,
            setup,
            activity,
            browser,
            graph,
            confirm,
            settings,
            back,
        }
    }

    pub fn present(&self) {
        self.window.present();
        self.ctx.send(Event::Refresh);
    }

    pub fn show_settings(&self) {
        self.ctx.go(Route::Settings);
        if self.settings.window.is_visible() {
            self.settings.window.present();
        }
    }

    fn fill_replaced(&self, replaced: &[Replaced]) {
        clear_list(&self.replaced);
        for one in replaced {
            let text = tv(
                copy::replaced(one.kind),
                &[("user", &one.user), ("path", &one.path)],
            );
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(text)
                .build();
            let open = button("replaced.open", &[]);
            let (going, path, rev) = (self.ctx.clone(), one.path.clone(), one.rev.clone());
            open.connect_clicked(move |_| {
                going.go(Route::Graph {
                    path: path.clone(),
                    node: Some(rev.clone()),
                });
            });
            let dismiss = button("replaced.dismiss", &["flat"]);
            let (sending, path) = (self.ctx.clone(), one.path.clone());
            dismiss.connect_clicked(move |_| {
                sending.send(Event::DismissReplaced { path: path.clone() });
            });
            row.add_suffix(&open);
            row.add_suffix(&dismiss);
            self.replaced.append(&row);
        }
    }

    pub fn render(&self, state: State) {
        let old = self.ctx.state.replace(state.clone());
        let state = &state;
        let connected = state.connection == Connection::Connected;
        let folder = state.folder.as_ref();

        let setting_up = folder.is_some() && (!connected || state.route == Route::Setup);
        let (page, tab) = match &state.route {
            Route::Settings => (None, None),
            _ if setting_up => (Some("setup"), None),
            Route::Activity => (Some("activity"), Some(0)),
            Route::Browser { .. } => (Some("browser"), Some(1)),
            Route::Graph { .. } => (Some("graph"), Some(2)),
            _ => (None, None),
        };
        if let Some(page) = page {
            let leaving = self
                .pages
                .visible_child_name()
                .is_some_and(|shown| shown == "setup");
            if leaving && page != "setup" {
                self.setup.forget_secret();
            }
            self.pages.set_visible_child_name(page);
            *self.back.borrow_mut() = state.route.clone();
            for (index, button) in self.tab.iter().enumerate() {
                button.set_active(tab == Some(index));
            }
        }
        self.tabs.set_visible(connected);
        self.show_deleted.set_enabled(state.owner);
        self.show_deleted
            .set_state(&state.show_deleted.to_variant());

        let name = state.name.clone().filter(|_| connected);
        self.title
            .set_title(&name.unwrap_or_else(|| t("app.title")));
        let synced = folder.filter(|_| connected).map(|folder| &folder.synced);
        let (status, _) = synced.and_then(sync_status).unwrap_or_default();
        self.failed.render(synced);
        self.syncing.render(synced);
        self.title.set_subtitle(&status);

        let progress = state.working.and_then(|working| working.progress);
        let busy = state.loading || (state.working.is_some() && progress.is_none());
        self.busy.set_visible(busy);
        self.busy.set_spinning(busy);
        self.progress.set_visible(progress.is_some());
        if let Some(progress) = progress {
            self.progress.set_fraction(progress);
        }

        if let Some(notice) = &state.notice {
            self.notice
                .set_title(&format!("{} {}", copy::notice(notice.kind), notice.detail));
        }
        self.notice.set_revealed(state.notice.is_some());

        let replaced = folder
            .filter(|_| connected)
            .map_or(&[][..], |folder| &folder.replaced);
        let drawn = old
            .folder
            .as_ref()
            .map_or(&[][..], |folder| &folder.replaced);
        if replaced != drawn || (replaced.is_empty() && self.replaced.first_child().is_some()) {
            self.fill_replaced(replaced);
        }
        self.replaced.set_visible(!replaced.is_empty());

        self.setup.render(state);
        if connected {
            self.activity.render(state, &old);
            self.browser.render(state, &old);
            self.graph.render(state, &old);
        }
        self.settings.render(state, &old, &self.ctx);

        let count = |state: &State| -> u32 {
            let folders = state.folder.iter().flat_map(|folder| &folder.folders);
            folders.map(|folder| folder.replaced).sum()
        };
        let left_settings = old.route == Route::Settings && state.route == Route::Setup;
        if count(state) > count(&old) || left_settings {
            self.present();
        }
        if self.settings.window.is_visible() {
            self.confirm.render(state, &self.settings.window);
        } else {
            self.confirm.render(state, &self.window);
        }
    }
}
