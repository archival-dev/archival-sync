//! The app's wording, from the one table every Archival Sync UI reads.

use archival_sync::ui::Kind;
use archival_sync_app::{NoticeKind, Plan, Standing};
use std::{collections::HashMap, sync::LazyLock};

static TABLE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../copy/en.json")).expect("the copy is a table")
});

pub fn t(key: &str) -> String {
    tv(key, &[])
}

/// The copy for `key` with each `{name}` replaced from `values`. Copy written as `one | other`
/// uses the first form when `count` is 1.
pub fn tv(key: &str, values: &[(&str, &str)]) -> String {
    let Some(copy) = TABLE.get(key) else {
        return key.to_string();
    };
    let forms: Vec<&str> = copy.split(" | ").collect();
    let one = values
        .iter()
        .any(|(name, value)| *name == "count" && *value == "1");
    let mut text = match forms[..] {
        [first, other] => if one { first } else { other }.to_string(),
        _ => copy.clone(),
    };
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

pub fn kind(kind: Kind) -> String {
    t(match kind {
        Kind::Edit => "kind.edit",
        Kind::Merge => "kind.merge",
        Kind::Reset => "kind.reset",
        Kind::Promote => "kind.promote",
    })
}

pub fn notice(kind: NoticeKind) -> String {
    t(match kind {
        NoticeKind::ConnectFailed => "notice.connect-failed",
        NoticeKind::LoadFailed => "notice.load-failed",
        NoticeKind::DownloadFailed => "notice.download-failed",
        NoticeKind::ActionFailed => "notice.action-failed",
        NoticeKind::SetupFailed => "notice.setup-failed",
        NoticeKind::FolderOverlaps => "notice.folder-overlaps",
        NoticeKind::SyncFailed => "notice.sync-failed",
        NoticeKind::AccountFailed => "notice.account-failed",
    })
}

pub fn replaced(kind: Kind) -> &'static str {
    match kind {
        Kind::Edit | Kind::Merge => "replaced.edit",
        Kind::Reset => "replaced.reset",
        Kind::Promote => "replaced.promote",
    }
}

pub fn plan(plan: Plan) -> String {
    t(match plan {
        Plan::Free => "settings.plan.free",
        Plan::Paid => "settings.plan.paid",
    })
}

pub fn standing(standing: Standing) -> Option<String> {
    Some(t(match standing {
        Standing::Ok => return None,
        Standing::OverFreeLimit => "settings.plan.standing.over-free-limit",
        Standing::PaymentFailed => "settings.plan.standing.payment-failed",
        Standing::Lapsed => "settings.plan.standing.lapsed",
        Standing::Disabled => "settings.plan.standing.disabled",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    #[test]
    fn fills_values_and_picks_the_plural_form() {
        assert_eq!(tv("nav.synced", &[("time", "now")]), "Synced now");
        assert_eq!(tv("graph.row.files", &[("count", "1")]), "1 file");
        assert_eq!(tv("graph.row.files", &[("count", "3")]), "3 files");
    }

    /// Every string literal in `source` shaped like a key of one of the table's sections.
    fn keys_in(source: &str, found: &mut Vec<String>) {
        let sections: Vec<&str> = TABLE
            .keys()
            .filter_map(|key| key.split('.').next())
            .collect();
        let mut chars = source.chars();
        let mut literal: Option<String> = None;
        while let Some(c) = chars.next() {
            match (&mut literal, c) {
                (Some(_), '\\') => {
                    chars.next();
                }
                (Some(text), '"') => {
                    let mut parts = text.split('.');
                    let section = parts.next().unwrap_or_default();
                    let shaped = text
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c == '.' || c == '-');
                    if shaped && parts.next().is_some() && sections.contains(&section) {
                        found.push(text.clone());
                    }
                    literal = None;
                }
                (Some(text), c) => text.push(c),
                (None, '"') => literal = Some(String::new()),
                (None, _) => {}
            }
        }
    }

    fn sources(dir: &Path, found: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                keys_in(&fs::read_to_string(path).unwrap(), found);
            }
        }
    }

    #[test]
    fn every_key_the_app_uses_is_in_the_table() {
        let mut keys = Vec::new();
        sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut keys,
        );
        assert!(keys.len() > 100);
        for key in keys {
            assert!(TABLE.contains_key(&key), "no copy for {key}");
        }
    }

    #[test]
    fn the_desktop_entry_uses_the_table() {
        let entry = include_str!("../data/dev.archival.sync.desktop");
        assert!(entry.contains(&format!("\nName={}\n", t("app.name"))));
        assert!(entry.contains(&format!("\nComment={}\n", t("app.summary"))));
    }

    #[test]
    fn the_file_manager_extension_uses_the_table() {
        let extension = include_str!("../extensions/archival-sync.py");
        assert!(extension.contains(&format!("\nOPEN = \"{}\"\n", t("badge.open"))));
    }
}
