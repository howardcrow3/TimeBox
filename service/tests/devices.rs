//! Real databases on several devices, kept the same through the real service.
mod running;

use std::sync::Mutex;

use running::Running;
use timebox_core::{Item, NewItem, Store, Who};
use timebox_devices::{is_on, waiting, Device, Devices, Error};

struct Computer {
    name: &'static str,
    keys: String,
    site: String,
    store: Mutex<Store>,
}

impl Computer {
    fn new(s: &Running, name: &'static str) -> Self {
        Self {
            name,
            keys: Device::new().to_text().to_string(),
            site: s.1.clone(),
            store: Mutex::new(Store::in_memory().unwrap()),
        }
    }
    /// Opened again each time, as after a restart.
    fn sync(&self) -> Devices<'_> {
        let device = Device::from_text(&self.keys).unwrap();
        Devices::new(&self.site, device, &self.store, self.name).unwrap()
    }
    fn with<T>(&self, f: impl FnOnce(&Store) -> T) -> T {
        f(&self.store.lock().unwrap())
    }
    fn add(&self, title: &str) -> Item {
        self.with(|s| s.put(&NewItem::own(title)).unwrap())
    }
    fn titles(&self) -> Vec<String> {
        let mut all: Vec<_> = self.with(|s| s.items().unwrap());
        all.sort_by_key(|i| i.created_at);
        all.into_iter().map(|i| i.title).collect()
    }
    fn members(&self) -> Vec<(String, String)> {
        let all = self.with(|s| s.members().unwrap());
        let mut all: Vec<_> = all.into_iter().map(|m| (m.role, m.name)).collect();
        all.sort();
        all
    }
    async fn link(&self, to: &Self) {
        let code = to.sync().ask().await.unwrap();
        assert!(!to.sync().let_in(&code).await.unwrap());
        self.sync().add(&code).await.unwrap();
        assert!(to.sync().let_in(&code).await.unwrap());
        to.sync().round().await.unwrap();
        self.sync().round().await.unwrap();
    }
}

#[tokio::test]
async fn two_computers_show_the_same() {
    let s = Running::new().await;
    let (mac, pc) = (Computer::new(&s, "Mac"), Computer::new(&s, "PC"));
    mac.add("From the Mac");
    pc.add("From the PC");
    assert!(matches!(mac.sync().round().await, Err(Error::Off)));
    mac.sync().start().await.unwrap();
    assert!(mac.with(|s| is_on(s).unwrap() && waiting(s).unwrap()));
    mac.sync().round().await.unwrap();
    assert!(!mac.with(|s| waiting(s).unwrap()));
    mac.link(&pc).await;
    assert_eq!(mac.titles().len(), 2);
    assert_eq!(mac.titles(), pc.titles());
    assert_eq!(mac.members(), pc.members());
    let names: Vec<_> = pc.members().into_iter().map(|m| m.1).collect();
    assert_eq!(names, ["Mac", "PC", ""]);

    // Both change things while apart, and one shares a task with AI services.
    let id = mac.with(|s| s.items().unwrap()[0].id.clone());
    mac.with(|s| s.add_entry(&id, Who::You, "You", "a").unwrap());
    pc.with(|s| {
        s.add_step(&id, "b").unwrap();
        s.share(&id, true).unwrap();
    });
    assert!(pc.with(|s| waiting(s).unwrap()));
    for c in [&mac, &pc, &mac, &pc] {
        c.sync().round().await.unwrap();
    }
    for c in [&mac, &pc] {
        let i = c.with(|s| s.item(&id).unwrap());
        assert!(i.shared && i.steps.len() == 1);
        assert_eq!(c.with(|s| s.history(&id).unwrap().len()), 1);
        assert!(!c.sync().round().await.unwrap().changed);
        assert!(!c.with(|s| waiting(s).unwrap()));
    }
    mac.sync().end().await.unwrap();
    assert!(matches!(pc.sync().round().await, Err(Error::Out)));
    assert!(!mac.with(|s| is_on(s).unwrap()) && mac.members().is_empty());
    assert_eq!(mac.titles().len(), 2);
}

#[tokio::test]
async fn a_removed_computer_hears_nothing_more_and_the_code_lets_a_new_one_in() {
    let s = Running::new().await;
    let (mac, lost, new) = (
        Computer::new(&s, "Mac"),
        Computer::new(&s, "Lost"),
        Computer::new(&s, "New"),
    );
    mac.add("One");
    let code = mac.sync().start().await.unwrap();
    mac.sync().round().await.unwrap();
    mac.link(&lost).await;
    let id = lost.with(|s| {
        let all = s.members().unwrap();
        all.into_iter().find(|m| m.name == "Lost").unwrap().id
    });
    mac.sync().remove(&id).await.unwrap();
    mac.add("Two");
    mac.sync().round().await.unwrap();
    assert!(matches!(lost.sync().round().await, Err(Error::Out)));
    assert_eq!(lost.titles(), ["One"]);

    new.sync().recover(&code).await.unwrap();
    new.sync().round().await.unwrap();
    assert_eq!(new.titles(), ["One", "Two"]);
    assert!(new.sync().recover("nonsense").await.is_err());
    // The one that stayed learns of the new one, and then leaves by itself.
    mac.sync().round().await.unwrap();
    assert_eq!(mac.members().len(), 3);
    mac.sync().leave().await.unwrap();
    assert!(!mac.with(|s| is_on(s).unwrap()));
    new.add("Three");
    new.sync().round().await.unwrap();
    assert_eq!(new.members().len(), 2);
    // Back again as another device, with what it had.
    let again = Computer {
        keys: Device::new().to_text().to_string(),
        ..mac
    };
    again.add("Four");
    new.link(&again).await;
    assert_eq!(again.titles(), ["One", "Two", "Three", "Four"]);
    assert_eq!(new.titles(), again.titles());
    new.sync().leave().await.unwrap();
    again.sync().round().await.unwrap();
    again.sync().leave().await.unwrap();
}

#[tokio::test]
async fn a_lot_of_tasks_go_in_parts_and_later_as_one_copy() {
    let s = Running::new().await;
    let (mac, pc) = (Computer::new(&s, "Mac"), Computer::new(&s, "PC"));
    mac.with(|s| {
        for n in 0..300 {
            let id = s.put(&NewItem::own(&format!("Task {n}"))).unwrap().id;
            s.add_entry(&id, Who::You, "You", &"é".repeat(1_000))
                .unwrap();
        }
        let id = s.put(&NewItem::own("Too long")).unwrap().id;
        s.add_entry(&id, Who::You, "You", &"x".repeat(300_000))
            .unwrap();
    });
    mac.sync().start().await.unwrap();
    assert_eq!(mac.sync().round().await.unwrap().left_out, 1);
    for n in 0..310 {
        mac.add(&format!("Later {n}"));
        mac.sync().round().await.unwrap();
    }
    mac.link(&pc).await;
    assert_eq!(pc.titles().len(), 611);
    assert_eq!(pc.titles(), mac.titles());
    mac.sync().end().await.unwrap();
}
