use crate::{
    app::{action, Ctx},
    copy::{self, t, tv},
    format,
    views::{
        activity::Activity,
        browser::Browser,
        button, clear_list,
        confirm::Confirm,
        graph::GraphView,
        label,
        settings::{sync_status, Settings},
        setup::Setup,
    },
};
use adw::prelude::*;
use archival_sync_app::{Connection, Event, Replaced, Route, State};
use gtk::{gio, glib};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

type Tab = (&'static str, fn() -> Route);

pub struct Ui {
    pub ctx: Ctx,
    pub window: adw::ApplicationWindow,
    title: adw::WindowTitle,
    tabs: gtk::Box,
    tab: [gtk::ToggleButton; 3],
    sync: gtk::Button,
    main: gtk::Label,
    progress: gtk::ProgressBar,
    pulsing: Rc<Cell<bool>>,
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

fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append(Some(&t("nav.sync-now")), Some(&action("sync")));
    menu.append(Some(&t("nav.refresh")), Some(&action("refresh")));
    menu.append(Some(&t("nav.settings")), Some(&action("settings")));
    menu.append(Some(&t("tray.quit")), Some(&action("quit")));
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
        let sync = gtk::Button::from_icon_name("emblem-synchronizing-symbolic");
        sync.set_tooltip_text(Some(&t("nav.sync-now")));
        sync.set_action_name(Some(&action("sync")));
        let main = label("", &["monospace", "dim-label", "caption"]);
        let more = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu())
            .primary(true)
            .build();
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        header.pack_start(&tabs);
        header.pack_end(&more);
        header.pack_end(&sync);
        header.pack_end(&main);

        let progress = gtk::ProgressBar::new();
        progress.add_css_class("osd");
        let pulsing = Rc::new(Cell::new(false));
        let (bar, pulse) = (progress.clone(), pulsing.clone());
        glib::timeout_add_local(Duration::from_millis(120), move || {
            if pulse.get() {
                bar.pulse();
            }
            glib::ControlFlow::Continue
        });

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

        let view = adw::ToolbarView::builder().content(&pages).build();
        view.add_top_bar(&header);
        view.add_top_bar(&progress);
        view.add_top_bar(&notice);
        view.add_top_bar(&replaced);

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
        let settings = Settings::new(&ctx, move || returning.borrow().clone());
        let confirm = Confirm::new(&ctx);

        Ui {
            ctx,
            window,
            title,
            tabs,
            tab,
            sync,
            main,
            progress,
            pulsing,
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
        self.sync.set_visible(connected);

        let name = state.name.clone().filter(|_| connected);
        self.title
            .set_title(&name.unwrap_or_else(|| t("app.title")));
        let status = folder
            .filter(|_| connected)
            .and_then(|folder| sync_status(&folder.synced));
        self.title
            .set_subtitle(&status.map(|(text, _)| text).unwrap_or_default());
        let main = state
            .network
            .as_ref()
            .and_then(|network| network.main.as_deref());
        self.main
            .set_label(main.filter(|_| connected).map_or("", format::short_hash));
        self.main.set_opacity(if state.loading { 0.4 } else { 1.0 });

        self.progress.set_visible(state.working.is_some());
        let progress = state.working.and_then(|working| working.progress);
        self.pulsing
            .set(state.working.is_some() && progress.is_none());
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
            self.window.present();
        }
        if self.settings.window.is_visible() {
            self.confirm.render(state, &self.settings.window);
        } else {
            self.confirm.render(state, &self.window);
        }
    }
}
