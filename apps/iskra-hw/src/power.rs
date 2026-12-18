//! `iskra-hw power` (iskra-power.service, root): `org.freedesktop.UPower` with the one thing
//! cosmic-idle asks for, `OnBattery` (suspend_on_battery_time), from /sys/class/power_supply.
//! No upower daemon (C). `ISKRA_BATTERY_DIR` replaces the sysfs folder, for tests.
use iskra_hw as hw;
use std::path::Path;
use std::time::Duration;

#[path = "../../iskra-desktop/src/battery.rs"]
#[allow(dead_code)]
mod battery;

const PATH: &str = "/org/freedesktop/UPower";

fn on_battery(dir: &Path) -> bool {
    battery::read(dir).is_some_and(|b| b.discharging)
}

struct UPower {
    on_battery: bool,
}

#[zbus::interface(name = "org.freedesktop.UPower")]
impl UPower {
    #[zbus(property)]
    fn on_battery(&self) -> bool {
        self.on_battery
    }
}

pub fn serve() -> hw::R<()> {
    let (dir, _) = battery::dir();
    let err = |e: zbus::Error| e.to_string();
    let conn = zbus::blocking::connection::Builder::system()
        .and_then(|b| b.serve_at(PATH, UPower { on_battery: on_battery(&dir) }))
        .and_then(|b| b.name("org.freedesktop.UPower"))
        .and_then(|b| b.build())
        .map_err(err)?;
    let iface = conn.object_server().interface::<_, UPower>(PATH).map_err(err)?;
    // ponytail: polls every 10 s; a udev monitor if unplugging must count at once.
    loop {
        std::thread::sleep(Duration::from_secs(10));
        let now = on_battery(&dir);
        if std::mem::replace(&mut iface.get_mut().on_battery, now) != now {
            zbus::block_on(iface.get().on_battery_changed(iface.signal_emitter())).map_err(err)?;
        }
    }
}

#[cfg(test)]
mod power_tests {
    use super::*;

    #[test]
    fn on_battery_is_a_discharging_battery() {
        let root = std::env::temp_dir().join(format!("iskra-power-{}", std::process::id()));
        std::fs::create_dir_all(root.join("BAT0")).unwrap();
        std::fs::write(root.join("BAT0/capacity"), "80\n").unwrap();
        for (status, want) in [("Discharging", true), ("Charging", false), ("Full", false), ("Not charging", false)] {
            std::fs::write(root.join("BAT0/status"), status).unwrap();
            assert_eq!(on_battery(&root), want, "{status}");
        }
        std::fs::remove_dir_all(&root).unwrap();
        assert!(!on_battery(&root), "a desktop PC has no battery");
    }
}
