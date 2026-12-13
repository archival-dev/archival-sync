use crate::{
    app::Ctx,
    copy::{t, tv},
};
use adw::prelude::*;
use archival_sync_app::{Confirmation, Event, State};
use std::cell::RefCell;

pub struct Confirm {
    asking: RefCell<Option<(Confirmation, adw::AlertDialog)>>,
    ctx: Ctx,
}

fn question(confirming: &Confirmation) -> String {
    use Confirmation::*;
    let (key, name, value) = match confirming {
        Reset { path, .. } => ("confirm.reset", "path", path),
        Promote { path, .. } => ("confirm.promote", "path", path),
        ResetFolder { path, .. } => ("confirm.reset-folder", "path", path),
        DeleteWithHistory { path, folder: true } => {
            ("confirm.delete-folder-with-history", "path", path)
        }
        DeleteWithHistory {
            path,
            folder: false,
        } => ("confirm.delete-with-history", "path", path),
        RemoveFolder { path } => ("confirm.remove-folder", "path", path),
        RemoveMember { email } => ("confirm.remove-member", "email", email),
        OfferOwnership { email } => ("confirm.offer-ownership", "email", email),
        RevokeDevice { name, .. } => ("confirm.revoke-device", "name", name),
        DeleteFolder { name, .. } => ("confirm.delete-folder", "name", name),
        LeaveFolder { name, .. } => ("confirm.leave-folder", "name", name),
        AcceptOwnership { name, .. } => ("confirm.accept-ownership", "name", name),
        DeleteAccount => return t("confirm.delete-account"),
    };
    tv(key, &[(name, value)])
}

impl Confirm {
    pub fn new(ctx: &Ctx) -> Self {
        Confirm {
            asking: RefCell::default(),
            ctx: ctx.clone(),
        }
    }

    pub fn render(&self, state: &State, over: &impl IsA<gtk::Widget>) {
        let mut asking = self.asking.borrow_mut();
        if asking.as_ref().map(|(confirming, _)| confirming) == state.confirming.as_ref() {
            return;
        }
        if let Some((_, dialog)) = asking.take() {
            dialog.force_close();
        }
        let Some(confirming) = &state.confirming else {
            return;
        };
        let dialog = adw::AlertDialog::new(None, Some(&question(confirming)));
        dialog.add_responses(&[
            ("cancel", &t("confirm.cancel")),
            ("confirm", &t("confirm.ok")),
        ]);
        dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        if let Confirmation::DeleteFolder { name, .. } = confirming {
            let typed = gtk::Entry::new();
            typed.set_placeholder_text(Some(&tv("confirm.typed", &[("text", name)])));
            dialog.set_extra_child(Some(&typed));
            dialog.set_response_enabled("confirm", false);
            let (name, asked) = (name.clone(), dialog.clone());
            typed.connect_changed(move |typed| {
                asked.set_response_enabled("confirm", typed.text().trim() == name);
            });
        }
        let ctx = self.ctx.clone();
        dialog.connect_response(None, move |_, response| {
            if ctx.state.borrow().confirming.is_some() {
                ctx.send(if response == "confirm" {
                    Event::Confirm
                } else {
                    Event::Cancel
                });
            }
        });
        dialog.present(Some(over));
        *asking = Some((confirming.clone(), dialog));
    }
}
