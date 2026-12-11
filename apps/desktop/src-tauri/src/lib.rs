//! The desktop app: the shared app over the folders it keeps synced, with a tray icon and a window that draws
//! its state.

use archival_sync_app::{Answer, App, Event, FileStatus, Host, Key, Save, State};
use archival_sync_badges::Server as Badges;
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, OnceLock, Weak,
    },
};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    AppHandle, Emitter, Manager, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type Brain = Arc<App<Desktop>>;

struct Desktop {
    app: AppHandle,
    badges: Arc<Badges>,
    /// How many replaced revisions the last state drawn showed.
    replaced: AtomicU32,
}

impl Desktop {
    fn kept(&self, key: Key) -> Option<PathBuf> {
        let dir = self.app.path().app_config_dir().ok()?;
        Some(dir.join(key.as_str()))
    }
}

struct File(fs::File);

#[async_trait::async_trait]
impl Save for File {
    async fn write(&mut self, part: Vec<u8>) -> Answer<()> {
        self.0.write_all(&part).map_err(|e| e.to_string())
    }

    async fn finish(self: Box<Self>) -> Answer<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl Host for Desktop {
    fn render(&self, state: &State) {
        let folders = state.folder.iter().flat_map(|folder| &folder.folders);
        let roots: Vec<PathBuf> = folders.map(|folder| PathBuf::from(&folder.path)).collect();
        self.badges.set_roots(&roots);
        let _ = self.app.emit("state", state);
        let folders = state.folder.iter().flat_map(|folder| &folder.folders);
        let replaced = folders.map(|folder| folder.replaced).sum();
        if replaced > self.replaced.swap(replaced, Ordering::Relaxed) {
            if let Some(window) = self.app.get_webview_window("main") {
                let _ = window.show();
            }
        }
    }

    fn statuses_changed(&self, changed: &[(PathBuf, Option<FileStatus>)]) {
        for (path, status) in changed {
            self.badges.changed(path, status.map(FileStatus::as_str));
        }
    }

    fn recall(&self, key: Key) -> Option<String> {
        fs::read_to_string(self.kept(key)?).ok()
    }

    fn remember(&self, key: Key, value: Option<&str>) {
        let Some(path) = self.kept(key) else {
            return;
        };
        let _ = match value {
            Some(value) => path
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(path, value)),
            None => fs::remove_file(path),
        };
    }

    async fn save(&self, name: &str) -> Answer<Option<Box<dyn Save>>> {
        let dialog = self.app.dialog().file().set_file_name(name);
        let Some(target) = dialog.blocking_save_file() else {
            return Ok(None);
        };
        let path = target.into_path().map_err(|e| e.to_string())?;
        let file = fs::File::create(path).map_err(|e| e.to_string())?;
        Ok(Some(Box::new(File(file))))
    }

    async fn choose_folder(&self) -> Option<String> {
        let chosen = self.app.dialog().file().blocking_pick_folder()?;
        let path = chosen.into_path().ok()?;
        Some(path.display().to_string())
    }

    fn open_badge_settings(&self) {
        #[cfg(target_os = "macos")]
        let _ = self.app.run_on_main_thread(finder::open_settings);
    }

    fn open_url(&self, url: &str) {
        let _ = self.app.opener().open_url(url, None::<&str>);
    }

    #[cfg(feature = "cloud")]
    fn service(&self) -> String {
        std::env::var("ARCHIVAL_SYNC_SERVICE")
            .unwrap_or_else(|_| archival_sync_app::DEFAULT_SERVICE.into())
    }
}

#[tauri::command]
fn state(brain: tauri::State<Brain>) -> State {
    brain.state()
}

#[tauri::command]
async fn send(brain: tauri::State<'_, Brain>, event: Event) -> Result<(), ()> {
    brain.send(event).await;
    Ok(())
}

/// The app group the Finder extension carried in this app's bundle names in its `Info.plist`.
#[cfg(target_os = "macos")]
fn badge_group() -> Option<String> {
    let contents = std::env::current_exe()
        .ok()?
        .parent()?
        .parent()?
        .to_path_buf();
    let info = contents.join("PlugIns/ArchivalSyncFinder.appex/Contents/Info.plist");
    let info = plist::Value::from_file(info).ok()?;
    let group = info.as_dictionary()?.get("ArchivalSyncAppGroup")?;
    Some(group.as_string()?.to_string())
}

#[cfg(target_os = "macos")]
mod finder {
    use objc2::{class, msg_send};
    use objc2_foundation::{NSFileManager, NSString};
    use std::path::PathBuf;

    #[link(name = "FinderSync", kind = "framework")]
    extern "C" {}

    /// Whether the person has turned this app's Finder extension on.
    pub fn enabled() -> bool {
        // SAFETY: a class property of a framework this links, read with its declared type.
        unsafe { msg_send![class!(FIFinderSyncController), isExtensionEnabled] }
    }

    /// Where the extension looks for the app's socket. macOS lets a process into a group's
    /// container only after it has asked for the container this way.
    pub fn socket(group: &str) -> Option<PathBuf> {
        let group = NSString::from_str(group);
        let files = NSFileManager::defaultManager();
        let container = files.containerURLForSecurityApplicationGroupIdentifier(&group)?;
        let container = PathBuf::from(container.path()?.to_string());
        Some(container.join("badges.sock"))
    }

    pub fn open_settings() {
        // SAFETY: a class method of a framework this links that takes and returns nothing.
        unsafe {
            msg_send![
                class!(FIFinderSyncController),
                showExtensionManagementInterface
            ]
        }
    }
}

/// Tells the brain whether Finder shows badges, in an app that carries the extension.
fn report_badges(brain: &Brain) {
    #[cfg(target_os = "macos")]
    if badge_group().is_some() {
        let brain = brain.clone();
        tauri::async_runtime::spawn(async move {
            let on = finder::enabled();
            brain.send(Event::Badges { on }).await;
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = brain;
}

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let handle = app.handle();
            let copy: HashMap<String, String> =
                serde_json::from_str(include_str!("../../../ui/copy/en.json"))?;
            if let Some(window) = app.get_webview_window("main") {
                window.set_title(&copy["app.title"])?;
            }

            let asked: Arc<OnceLock<Weak<App<Desktop>>>> = Arc::default();
            let answering = asked.clone();
            let shown = handle.clone();
            let showing = asked.clone();
            let badges = Badges::new(
                move |path| {
                    let brain = answering.get()?.upgrade()?;
                    brain.file_status(path).map(FileStatus::as_str)
                },
                move |path| {
                    show(&shown);
                    let brain = showing.get().and_then(Weak::upgrade);
                    let path = path.display().to_string();
                    tauri::async_runtime::spawn(async move {
                        if let Some(brain) = brain {
                            brain.send(Event::ShowPath { path }).await;
                        }
                    });
                },
            );
            let brain: Brain = App::new(Desktop {
                app: handle.clone(),
                badges: badges.clone(),
                replaced: AtomicU32::new(0),
            });
            let _ = asked.set(Arc::downgrade(&brain));
            #[cfg(target_os = "macos")]
            if let Some(socket) = badge_group().and_then(|group| finder::socket(&group)) {
                tauri::async_runtime::spawn(badges.serve(socket));
            }
            #[cfg(windows)]
            tauri::async_runtime::spawn(badges.serve());
            tauri::async_runtime::block_on(brain.start());
            report_badges(&brain);
            app.manage(brain.clone());

            let items = ["open", "sync", "quit"].map(|id| {
                MenuItem::with_id(handle, id, &copy[&format!("tray.{id}")], true, None::<&str>)
            });
            let [open, sync, quit] = items;
            let menu = Menu::with_items(handle, &[&open?, &sync?, &quit?])?;
            let syncing = brain.clone();
            let tray = TrayIconBuilder::new()
                .icon_templated(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
                .menu(&menu)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "open" => show(app),
                    "sync" => {
                        let brain = syncing.clone();
                        tauri::async_runtime::spawn(async move {
                            brain.send(Event::SyncNow).await;
                        });
                    }
                    "quit" => app.exit(0),
                    _ => {}
                });
            tray.build(app)?;

            let set_up = brain.state().folder.is_some_and(|f| !f.folders.is_empty());
            if !set_up {
                show(handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window.hide();
            }
            WindowEvent::Focused(true) => report_badges(&window.state::<Brain>()),
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![state, send])
        .build(tauri::generate_context!())
        .expect("the app failed to start")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                show(app);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}
