use crate::{
    badges,
    host::{LinuxHost, ToUi},
    tray,
    window::Ui,
};
use adw::prelude::*;
use archival_sync_app::{App, Event, Route, State};
use gtk::{gio, glib};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

pub const ID: &str = "dev.archival.sync";

type Started = Rc<RefCell<Option<(Rc<Ui>, bool)>>>;

/// The full name of one of the application's actions.
pub fn action(name: &str) -> String {
    format!("app.{name}")
}

/// What every view is given: somewhere to send events, and the state last drawn for handlers
/// to read.
#[derive(Clone)]
pub struct Ctx {
    send: Rc<dyn Fn(Event)>,
    pub state: Rc<RefCell<State>>,
}

impl Ctx {
    pub fn send(&self, event: Event) {
        (self.send)(event);
    }

    pub fn go(&self, route: Route) {
        self.send(Event::Navigate(route));
    }
}

fn file_dialog(ui: &Ui) -> (gtk::FileDialog, Option<adw::ApplicationWindow>) {
    let dialog = gtk::FileDialog::builder().modal(true).build();
    (dialog, ui.window.is_visible().then(|| ui.window.clone()))
}

fn deliver(app: &adw::Application, ui: &Ui, message: ToUi) {
    match message {
        ToUi::State(_) => {}
        ToUi::ChooseFolder(answer) => {
            let (dialog, parent) = file_dialog(ui);
            dialog.select_folder(parent.as_ref(), gio::Cancellable::NONE, move |chosen| {
                let _ = answer.send(chosen.ok().and_then(|folder| folder.path()));
            });
        }
        ToUi::Save(name, answer) => {
            let (dialog, parent) = file_dialog(ui);
            dialog.set_initial_name(Some(&name));
            dialog.save(parent.as_ref(), gio::Cancellable::NONE, move |chosen| {
                let _ = answer.send(chosen.ok().and_then(|file| file.path()));
            });
        }
        ToUi::Open(url) => {
            let parent = ui.window.is_visible().then(|| ui.window.clone());
            gtk::UriLauncher::new(&url).launch(parent.as_ref(), gio::Cancellable::NONE, |_| {});
        }
        ToUi::Show => ui.present(),
        ToUi::ShowPath(path) => {
            ui.present();
            ui.ctx.send(Event::ShowPath { path });
        }
        ToUi::Settings => ui.show_settings(),
        ToUi::Quit => app.quit(),
    }
}

/// Builds the app and returns its window and whether it starts out of sight.
fn start(app: &adw::Application) -> (Rc<Ui>, bool) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the runtime failed to start");
    let (to_ui, from_engine) = async_channel::unbounded();
    let asked = badges::Engine::default();
    let badges = badges::server(asked.clone(), to_ui.clone());
    let engine = App::new(LinuxHost {
        ui: to_ui.clone(),
        config: glib::user_config_dir().join(ID),
        badges: badges.clone(),
    });
    let _ = asked.set(Arc::downgrade(&engine));
    runtime.block_on(engine.start());
    runtime.spawn(badges::serve(badges));
    let icon = runtime.block_on(tray::spawn(to_ui));
    let set_up = engine.state().folder.is_some_and(|f| !f.folders.is_empty());
    let hidden = icon.is_some() && set_up;

    let handle = runtime.handle().clone();
    let ctx = Ctx {
        send: Rc::new(move |event| {
            let engine = engine.clone();
            handle.spawn(async move { engine.send(event).await });
        }),
        state: Rc::default(),
    };
    ctx.send(Event::Badges {
        on: badges::extension_installed(),
    });
    let ui = Rc::new(Ui::new(app, ctx));

    let settings = gio::SimpleAction::new("settings", None);
    let showing = ui.clone();
    settings.connect_activate(move |_, _| showing.show_settings());
    let quit = gio::SimpleAction::new("quit", None);
    let quitting = app.clone();
    quit.connect_activate(move |_, _| quitting.quit());
    for (simple, accel) in [(settings, "<Control>comma"), (quit, "<Control>q")] {
        app.set_accels_for_action(&action(&simple.name()), &[accel]);
        app.add_action(&simple);
    }

    let drawing = ui.clone();
    let running = app.clone();
    glib::spawn_future_local(async move {
        let mut tray_status = Vec::new();
        while let Ok(first) = from_engine.recv().await {
            let mut latest = None;
            let mut next = Some(first);
            while let Some(message) = next {
                match message {
                    ToUi::State(state) => latest = Some(state),
                    other => deliver(&running, &drawing, other),
                }
                next = from_engine.try_recv().ok();
            }
            if let Some(state) = latest {
                let status = tray::status(&state);
                if let Some(icon) = icon.clone().filter(|_| status != tray_status) {
                    tray_status = status.clone();
                    runtime.spawn(async move { icon.update(|icon| icon.status = status).await });
                }
                drawing.render(*state);
            }
        }
    });

    let refreshing = ui.clone();
    glib::timeout_add_local(Duration::from_secs(15), move || {
        if refreshing.window.is_visible() {
            refreshing.ctx.send(Event::Refresh);
        }
        glib::ControlFlow::Continue
    });

    std::mem::forget(app.hold());
    (ui, hidden)
}

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(ID).build();
    let started: Started = Rc::default();
    let starting = started.clone();
    app.connect_startup(move |app| {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(include_str!("../style.css"));
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        *starting.borrow_mut() = Some(start(app));
    });
    app.connect_activate(move |_| {
        if let Some((ui, hidden)) = started.borrow_mut().as_mut() {
            if !std::mem::take(hidden) {
                ui.present();
            }
        }
    });
    app.run()
}
