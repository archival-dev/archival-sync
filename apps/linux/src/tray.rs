//! The status icon, on desktops that show StatusNotifierItems.

use crate::{
    copy::t,
    host::ToUi,
    views::settings::{sync_progress, sync_status},
};
use archival_sync_app::State;
use async_channel::Sender;
use ksni::{menu::StandardItem, Handle, MenuItem, TrayMethods};
use std::path::Path;

pub struct Icon {
    ui: Sender<ToUi>,
    /// How each folder that is syncing or failed to is doing, one to a line.
    pub status: Vec<String>,
    /// Where the icon is when the app runs from its build directory.
    icons: Option<String>,
}

impl Icon {
    fn item(&self, key: &str, message: fn() -> ToUi) -> MenuItem<Self> {
        let activate = Box::new(move |icon: &mut Self| {
            let _ = icon.ui.try_send(message());
        });
        StandardItem {
            label: t(key),
            activate,
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Icon {
    fn id(&self) -> String {
        crate::app::ID.into()
    }

    fn title(&self) -> String {
        t("app.title")
    }

    fn icon_name(&self) -> String {
        format!("{}-symbolic", crate::app::ID)
    }

    fn icon_theme_path(&self) -> String {
        self.icons.clone().unwrap_or_default()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.ui.try_send(ToUi::Show);
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: t("app.title"),
            description: self.status.join("\n"),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let status = self.status.iter().map(|line| {
            StandardItem {
                label: line.clone(),
                enabled: false,
                ..Default::default()
            }
            .into()
        });
        let separator = (!self.status.is_empty()).then_some(MenuItem::Separator);
        status
            .chain(separator)
            .chain([
                self.item("tray.open", || ToUi::Show),
                self.item("nav.settings", || ToUi::Settings),
                MenuItem::Separator,
                self.item("tray.quit", || ToUi::Quit),
            ])
            .collect()
    }
}

/// Shows the icon; `None` where the desktop has nowhere to show one.
pub async fn spawn(ui: Sender<ToUi>) -> Option<Handle<Icon>> {
    let icons = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/icons");
    let icons = icons.is_dir().then(|| icons.display().to_string());
    let sandboxed = Path::new("/.flatpak-info").exists();
    Icon {
        ui,
        icons,
        status: Vec::new(),
    }
    .disable_dbus_name(sandboxed)
    .spawn()
    .await
    .ok()
}

/// A line for each folder that is syncing or failed to.
pub fn status(state: &State) -> Vec<String> {
    let folders = state.folder.iter().flat_map(|folder| &folder.folders);
    let busy = folders.filter(|summary| {
        let synced = &summary.synced;
        synced.syncing || synced.removed || synced.error.is_some()
    });
    busy.map(|summary| {
        let name = Path::new(&summary.path).file_name();
        let name = name.map_or(summary.path.clone(), |name| {
            name.to_string_lossy().into_owned()
        });
        let (status, _) = sync_status(&summary.synced).unwrap_or_default();
        let shown = summary.synced.progress.as_ref().map(sync_progress);
        match shown.and_then(|shown| shown.fraction) {
            Some(fraction) => format!("{name}: {status} {:.0}%", fraction * 100.0),
            None => format!("{name}: {status}"),
        }
    })
    .collect()
}
