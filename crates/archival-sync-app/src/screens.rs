//! What each screen last read, so a screen shown again draws at once while it is read again.

use crate::{Route, State};
use archival_sync::ui;

const KEPT: usize = 32;

/// A screen that reads the folder, apart from what is selected in it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Screen {
    Activity,
    Browser {
        commit: Option<String>,
        path: String,
    },
    Graph {
        path: String,
    },
}

impl Screen {
    pub(crate) fn of(route: &Route) -> Option<Screen> {
        match route {
            Route::Activity => Some(Screen::Activity),
            Route::Browser { commit, path } => Some(Screen::Browser {
                commit: commit.clone(),
                path: path.clone(),
            }),
            Route::Graph { path, .. } => Some(Screen::Graph { path: path.clone() }),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(crate) enum Read {
    Sessions(Vec<ui::Session>),
    Listing(ui::Listing),
    Graph(ui::Graph),
}

impl Read {
    pub(crate) fn show(self, state: &mut State) {
        match self {
            Read::Sessions(sessions) => state.sessions = Some(sessions),
            Read::Listing(listing) => state.listing = Some(listing),
            Read::Graph(graph) => state.graph = Some(graph),
        }
    }
}

struct Kept {
    screen: Screen,
    show_deleted: bool,
    load: u64,
    read: Read,
}

/// Newest first.
#[derive(Default)]
pub(crate) struct Screens(Vec<Kept>);

impl Screens {
    pub(crate) fn get(&self, screen: &Screen, show_deleted: bool) -> Option<Read> {
        (self.0.iter())
            .find(|kept| kept.screen == *screen && kept.show_deleted == show_deleted)
            .map(|kept| kept.read.clone())
    }

    #[cfg(feature = "folder")]
    pub(crate) fn has(&self, screen: &Screen, show_deleted: bool) -> bool {
        (self.0.iter()).any(|kept| kept.screen == *screen && kept.show_deleted == show_deleted)
    }

    /// Keeps what load number `load` read, unless a later load of the screen is already kept.
    pub(crate) fn keep(
        &mut self,
        screen: Screen,
        show_deleted: bool,
        load: u64,
        read: Read,
    ) -> bool {
        let same = |kept: &Kept| kept.screen == screen && kept.show_deleted == show_deleted;
        if let Some(at) = self.0.iter().position(same) {
            if self.0[at].load > load {
                return false;
            }
            self.0.remove(at);
        }
        self.0.insert(
            0,
            Kept {
                screen,
                show_deleted,
                load,
                read,
            },
        );
        self.0.truncate(KEPT);
        true
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(path: &str, commit: &str) -> Read {
        Read::Listing(ui::Listing {
            commit: commit.into(),
            path: path.into(),
            entries: Vec::new(),
        })
    }

    fn commit_of(read: Option<Read>) -> Option<String> {
        match read {
            Some(Read::Listing(listing)) => Some(listing.commit),
            _ => None,
        }
    }

    #[test]
    fn a_later_load_is_not_replaced_by_an_earlier_one() {
        let mut screens = Screens::default();
        let root = Screen::Browser {
            commit: None,
            path: String::new(),
        };
        assert!(screens.keep(root.clone(), false, 2, listing("", "newer")));
        assert!(!screens.keep(root.clone(), false, 1, listing("", "older")));
        assert_eq!(
            commit_of(screens.get(&root, false)).as_deref(),
            Some("newer")
        );
        assert_eq!(commit_of(screens.get(&root, true)), None);
    }

    #[test]
    fn the_oldest_screens_are_let_go() {
        let mut screens = Screens::default();
        let at = |n: usize| Screen::Graph {
            path: n.to_string(),
        };
        for n in 0..=KEPT {
            screens.keep(at(n), false, n as u64, listing("", ""));
        }
        assert!(screens.get(&at(0), false).is_none());
        assert!(screens.get(&at(KEPT), false).is_some());
    }
}
