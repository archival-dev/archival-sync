//! The status icon, on desktops that show StatusNotifierItems.

use crate::{copy::t, host::ToUi};
use async_channel::Sender;
use ksni::{menu::StandardItem, Handle, MenuItem, TrayMethods};
use std::path::Path;

pub struct Icon {
    ui: Sender<ToUi>,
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

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            self.item("tray.open", || ToUi::Show),
            self.item("nav.settings", || ToUi::Settings),
            MenuItem::Separator,
            self.item("tray.quit", || ToUi::Quit),
        ]
    }
}

/// Shows the icon; `None` where the desktop has nowhere to show one.
pub async fn spawn(ui: Sender<ToUi>) -> Option<Handle<Icon>> {
    let icons = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/icons");
    let icons = icons.is_dir().then(|| icons.display().to_string());
    let sandboxed = Path::new("/.flatpak-info").exists();
    Icon { ui, icons }
        .disable_dbus_name(sandboxed)
        .spawn()
        .await
        .ok()
}
