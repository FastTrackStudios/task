//! A device's own settings: which view the calendar opened in, whether the
//! to-do list is a list or a board, where I am. Per device, never in a
//! document (old Task's `local_store`): a screen reads one on opening and
//! writes one when the person changes it.

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use dioxus::prelude::*;

/// Where a device keeps them: `localStorage`, a JSON file, or memory.
pub trait DeviceStore {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str);
}

/// A device store a screen can hold.
#[derive(Clone)]
pub struct Device(Rc<dyn DeviceStore>);

impl PartialEq for Device {
    fn eq(&self, other: &Device) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Device {
    pub fn new(store: impl DeviceStore + 'static) -> Device {
        Device(Rc::new(store))
    }

    /// Settings held in memory, gone when the process ends.
    pub fn in_memory() -> Device {
        Device::new(MemoryDevice::default())
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.0.get(key)
    }

    pub fn set(&self, key: &str, value: &str) {
        self.0.set(key, value);
    }

    pub fn flag(&self, key: &str, default: bool) -> bool {
        self.get(key).map_or(default, |value| value == "true")
    }

    pub fn set_flag(&self, key: &str, on: bool) {
        self.set(key, if on { "true" } else { "false" });
    }
}

/// The in-memory store.
#[derive(Default)]
pub struct MemoryDevice {
    values: RefCell<BTreeMap<String, String>>,
}

impl DeviceStore for MemoryDevice {
    fn get(&self, key: &str) -> Option<String> {
        self.values.borrow().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) {
        self.values.borrow_mut().insert(key.to_string(), value.to_string());
    }
}

/// The device store the host provided (`KitProvider`).
pub fn use_device() -> Device {
    use_context::<Device>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_read_back_and_a_flag_has_a_default() {
        let device = Device::in_memory();
        assert_eq!(device.get("task.schedule.view"), None);
        device.set("task.schedule.view", "week");
        assert_eq!(device.get("task.schedule.view").as_deref(), Some("week"));
        assert!(device.flag("tasks_active", true));
        device.set_flag("tasks_active", false);
        assert!(!device.flag("tasks_active", true));
    }
}
