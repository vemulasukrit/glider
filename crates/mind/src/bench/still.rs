//! The smallest pretend PC: it answers exactly what a test has told it. For tests of single rules;
//! the world with windows, files and mail is the bench's own.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use glider_core::Scene;

use crate::attempt::{Met, Need};
use crate::check::{Check, Found};
use crate::world::{Load, World};

/// 24 December 2026, 10:00 in India.
const START: u64 = 1_798_086_600;

pub struct StillWorld {
    inside: Mutex<Inside>,
}

struct Inside {
    needs: HashMap<Need, Met>,
    checks: HashMap<String, Found>,
    versions: HashMap<String, String>,
    now: SystemTime,
    load: Load,
}

impl Default for StillWorld {
    fn default() -> StillWorld {
        let load = Load { free_mb: 8_000, cpu: 0.1, battery: None, plugged: true };
        let inside =
            Inside { needs: HashMap::new(), checks: HashMap::new(), versions: HashMap::new(), now: UNIX_EPOCH + Duration::from_secs(START), load };
        StillWorld { inside: Mutex::new(inside) }
    }
}

impl StillWorld {
    fn inside(&self) -> std::sync::MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Whatever was not set is `NotKnown`.
    pub fn set_need(&self, need: Need, met: Met) {
        self.inside().needs.insert(need, met);
    }
    /// By the text of the check. Whatever was not set cannot be told.
    pub fn set_check(&self, check: &Check, found: Found) {
        self.inside().checks.insert(check.to_string(), found);
    }
    pub fn set_version(&self, app: &str, version: &str) {
        self.inside().versions.insert(app.into(), version.into());
    }
    pub fn set_load(&self, load: Load) {
        self.inside().load = load;
    }
    pub fn pass(&self, time: Duration) {
        self.inside().now += time;
    }
}

impl World for StillWorld {
    fn probe(&self, n: &Need) -> Met {
        self.inside().needs.get(n).copied().unwrap_or(Met::NotKnown)
    }
    fn check(&self, c: &Check, _: &Scene) -> Found {
        self.inside().checks.get(&c.to_string()).cloned().unwrap_or_else(|| Found::CannotTell("not set".into()))
    }
    fn version(&self, app: &str) -> Option<String> {
        self.inside().versions.get(app).cloned()
    }
    fn now(&self) -> SystemTime {
        self.inside().now
    }
    fn load(&self) -> Load {
        self.inside().load
    }
}

#[test]
fn it_says_what_it_was_told() {
    let world = StillWorld::default();
    assert_eq!(crate::when::stamp(world.now(), 330), "2026-12-24T10:00:00.000+05:30");
    let need = Need::Space("d:".into());
    assert_eq!(world.probe(&need), Met::NotKnown);
    world.set_need(need.clone(), Met::No);
    world.set_check(&Check::UserSays, Found::Yes("yes".into()));
    world.set_version("excel", "16.0");
    world.set_load(Load::default());
    world.pass(Duration::from_secs(60));
    assert_eq!(world.probe(&need), Met::No);
    assert!(world.check(&Check::UserSays, &Scene::default()).is_yes());
    assert_eq!((world.version("excel").as_deref(), world.load().free_mb), (Some("16.0"), 0));
    assert_eq!(crate::when::clock(world.now(), 330), "10:01");
}
