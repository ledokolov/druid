//! Сон вкладок: фоновая вкладка без дела засыпает через время из настроек
//! (по умолчанию 5 минут), а когда в системе мало памяти — через 1 минуту.

use std::time::{Duration, Instant};

use sysinfo::System;

use super::{TabId, TabManager};

/// Срок по умолчанию (в тестах).
#[cfg(test)]
const IDLE: Duration = Duration::from_secs(5 * 60);
/// То же, когда памяти мало.
pub const IDLE_LOW_MEMORY: Duration = Duration::from_secs(60);
/// Как часто проверять вкладки.
pub const CHECK_EVERY: Duration = Duration::from_secs(15);
/// Памяти мало, если свободно меньше этой доли от всей.
const LOW_MEMORY_RATIO: f64 = 0.12;

pub struct SleepPolicy {
    system: Option<System>,
    memory_low: bool,
    /// Срок из переменной окружения для проверки; иначе берётся из настроек.
    idle_override: Option<Duration>,
    pub check_every: Duration,
}

impl SleepPolicy {
    /// Переменная окружения `DRUID_SLEEP_AFTER=<секунды>` ускоряет сон — для проверки.
    pub fn new() -> Self {
        let override_secs = std::env::var("DRUID_SLEEP_AFTER").ok().and_then(|v| v.parse::<u64>().ok());
        let (idle_override, check_every) = match override_secs {
            Some(secs) => (Some(Duration::from_secs(secs)), Duration::from_secs(1)),
            None => (None, CHECK_EVERY),
        };
        Self { system: System::new().ok(), memory_low: false, idle_override, check_every }
    }

    /// Срок сна: `None` — вкладки не усыпляются.
    fn idle(&self) -> Option<Duration> {
        if let Some(d) = self.idle_override {
            return Some(d);
        }
        match crate::settings::current().sleep_minutes {
            0 => None,
            m => Some(Duration::from_secs(m as u64 * 60)),
        }
    }

    pub fn memory_low(&self) -> bool {
        self.memory_low
    }

    fn refresh_memory(&mut self) {
        let Some(system) = self.system.as_mut() else { return };
        system.refresh_memory();
        let total = system.total_memory();
        if total > 0 {
            self.memory_low = (system.available_memory() as f64) < total as f64 * LOW_MEMORY_RATIO;
        }
    }

    /// Проверить вкладки и усыпить те, что простояли дольше срока.
    /// Возвращает id уснувших вкладок.
    pub fn check(&mut self, tabs: &mut TabManager, now: Instant) -> Vec<TabId> {
        self.refresh_memory();
        // «Никогда» — значит никогда, даже при нехватке памяти.
        let Some(idle) = self.idle() else { return Vec::new() };
        let limit = if self.memory_low { IDLE_LOW_MEMORY.min(idle) } else { idle };
        put_to_sleep(tabs, now, limit)
    }
}

/// Усыпить фоновые вкладки, которые простояли дольше `limit`.
/// Не трогаем открытую вкладку и вкладки, где играет видео или звук.
pub fn put_to_sleep(tabs: &mut TabManager, now: Instant, limit: Duration) -> Vec<TabId> {
    let active = tabs.active_id();
    let mut slept = Vec::new();
    for tab in tabs.tabs_mut() {
        let idle_enough = tab.hidden_since.is_some_and(|since| now.duration_since(since) >= limit);
        if tab.id != active && !tab.is_asleep() && !tab.playing && idle_enough {
            tab.sleep();
            slept.push(tab.id);
        }
    }
    slept
}

#[cfg(test)]
mod tests {
    use super::*;

    // WebView в тестах не создать, поэтому проверяем выбор вкладок на спящих:
    // спящие не должны «усыпляться» повторно, активная — никогда.
    #[test]
    fn asleep_and_active_tabs_are_skipped() {
        let mut m = TabManager::new();
        m.insert(None, "a".into(), String::new());
        m.insert(None, "b".into(), String::new());
        let later = Instant::now() + Duration::from_secs(3600);
        assert!(put_to_sleep(&mut m, later, IDLE).is_empty());
    }

    #[test]
    fn hidden_since_tracks_switching() {
        let mut m = TabManager::new();
        let a = m.insert(None, "a".into(), String::new());
        let b = m.insert(None, "b".into(), String::new());
        m.select(a);
        assert!(m.get(a).unwrap().hidden_since.is_none());
        assert!(m.get(b).unwrap().hidden_since.is_some());
        m.select(b);
        assert!(m.get(a).unwrap().hidden_since.is_some());
        assert!(m.get(b).unwrap().hidden_since.is_none());
    }
}
