//! A single fallible read of the data needed by the menubar.

use crate::{Application, Store, StoreError};

#[derive(Clone, Debug)]
pub struct StoreSnapshot {
    pub apps: Vec<Application>,
    pub running: bool,
}

impl StoreSnapshot {
    pub fn load(store: &Store) -> Result<Self, StoreError> {
        Ok(Self {
            apps: store.list()?,
            running: store.is_running()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NewApplication;

    #[test]
    fn empty_store_is_not_an_error() {
        let store = Store::open_in_memory().unwrap();
        let snapshot = StoreSnapshot::load(&store).unwrap();
        assert!(snapshot.apps.is_empty());
        assert!(snapshot.running);
    }

    #[test]
    fn reads_applications_and_running_flag() {
        let store = Store::open_in_memory().unwrap();
        let app = store
            .insert(
                &NewApplication {
                    company: "A".into(),
                    role: "R".into(),
                    match_pct: 80,
                },
                10,
            )
            .unwrap();
        store.set_running(false).unwrap();
        let snapshot = StoreSnapshot::load(&store).unwrap();
        assert_eq!(snapshot.apps, vec![app]);
        assert!(!snapshot.running);
    }
}
