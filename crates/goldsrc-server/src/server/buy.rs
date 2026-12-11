//! Buy menus and buy commands.

use std::time::Instant;

use super::Server;
use super::rules::Phase;
use crate::game::{BuyMenu, Menu, Team};
use crate::usermsg::{self, UserMsg};
use crate::weapons::table::{self, Slot, weapon};

const KEYS_ALL: u16 = 0b10_1111_1111;
const VEST_PRICE: i32 = 650;
const HELMET_PRICE: i32 = 350;
const VEST_HELMET_PRICE: i32 = 1000;
const DEFUSER_PRICE: i32 = 200;
const MIN_BUY_TIME: f32 = 15.0;

/// Weapon names and the aliases the stock client binds to them.
const ALIASES: [(&str, &str); 45] = [
    ("galil", "galil"),
    ("defender", "galil"),
    ("ak47", "ak47"),
    ("cv47", "ak47"),
    ("scout", "scout"),
    ("sg552", "sg552"),
    ("krieg552", "sg552"),
    ("awp", "awp"),
    ("magnum", "awp"),
    ("g3sg1", "g3sg1"),
    ("d3au1", "g3sg1"),
    ("famas", "famas"),
    ("clarion", "famas"),
    ("m4a1", "m4a1"),
    ("aug", "aug"),
    ("bullpup", "aug"),
    ("sg550", "sg550"),
    ("krieg550", "sg550"),
    ("glock", "glock18"),
    ("9x19mm", "glock18"),
    ("usp", "usp"),
    ("km45", "usp"),
    ("p228", "p228"),
    ("228compact", "p228"),
    ("deagle", "deagle"),
    ("nighthaw", "deagle"),
    ("elites", "elite"),
    ("fn57", "fiveseven"),
    ("fiveseven", "fiveseven"),
    ("m3", "m3"),
    ("12gauge", "m3"),
    ("xm1014", "xm1014"),
    ("autoshotgun", "xm1014"),
    ("mac10", "mac10"),
    ("tmp", "tmp"),
    ("mp", "tmp"),
    ("mp5", "mp5navy"),
    ("smg", "mp5navy"),
    ("ump45", "ump45"),
    ("p90", "p90"),
    ("c90", "p90"),
    ("m249", "m249"),
    ("glock18", "glock18"),
    ("elite", "elite"),
    ("mp5navy", "mp5navy"),
];

const CT_ONLY: [&str; 6] = ["aug", "famas", "fiveseven", "m4a1", "sg550", "tmp"];
const T_ONLY: [&str; 6] = ["ak47", "elite", "g3sg1", "galil", "mac10", "sg552"];

fn allowed(team: Team, name: &str) -> bool {
    match team {
        Team::CounterTerrorist => !T_ONLY.contains(&name),
        Team::Terrorist => !CT_ONLY.contains(&name),
        _ => false,
    }
}

/// The weapon behind a menu key, by team.
fn menu_weapon(menu: BuyMenu, key: u32, ct: bool) -> Option<&'static str> {
    let list: &[&str] = match (menu, ct) {
        (BuyMenu::Pistol, true) => &["glock18", "usp", "p228", "deagle", "fiveseven"],
        (BuyMenu::Pistol, false) => &["glock18", "usp", "p228", "deagle", "elite"],
        (BuyMenu::Shotgun, _) => &["m3", "xm1014"],
        (BuyMenu::Smg, true) => &["tmp", "mp5navy", "ump45", "p90"],
        (BuyMenu::Smg, false) => &["mac10", "mp5navy", "ump45", "p90"],
        (BuyMenu::Rifle, true) => &["famas", "scout", "m4a1", "aug", "sg550", "awp"],
        (BuyMenu::Rifle, false) => &["galil", "ak47", "scout", "sg552", "awp", "g3sg1"],
        (BuyMenu::MachineGun, _) => &["m249"],
        _ => &[],
    };
    list.get(usize::try_from(key).ok()?.checked_sub(1)?)
        .copied()
}

impl Server {
    pub(super) fn buy_command(&mut self, slot: usize, verb: &str, args: &[String]) -> bool {
        let verb = verb.to_ascii_lowercase();
        if let Some(&(_, name)) = ALIASES.iter().find(|(a, _)| *a == verb) {
            self.buy_weapon(slot, name);
            return true;
        }
        match verb.as_str() {
            "buy" => self.open_buy_menu(slot, BuyMenu::Main),
            "buyequip" => self.open_buy_menu(slot, BuyMenu::Equipment),
            "buyammo1" => {
                self.buy_ammo(slot, Slot::Primary, false);
            }
            "buyammo2" => {
                self.buy_ammo(slot, Slot::Pistol, false);
            }
            "primammo" => {
                self.buy_ammo(slot, Slot::Primary, true);
            }
            "secammo" => {
                self.buy_ammo(slot, Slot::Pistol, true);
            }
            "vest" => self.buy_vest(slot, false),
            "vesthelm" => self.buy_vest(slot, true),
            "flash" => self.buy_grenade(slot, table::FLASHBANG),
            "hegren" => self.buy_grenade(slot, table::HEGRENADE),
            "sgren" => self.buy_grenade(slot, table::SMOKEGRENADE),
            "defuser" => self.buy_defuser(slot),
            "nvgs" | "shield" => {
                if self.can_buy(slot) {
                    self.center_print(Some(slot), "Not available on this server yet");
                }
            }
            "client_buy_open" => {
                let inside = self.clients[slot]
                    .as_ref()
                    .is_some_and(|c| c.game.in_buy_zone);
                if !inside {
                    self.send_to(slot, &usermsg::empty("BuyClose"));
                }
            }
            "client_buy_close" | "cl_autobuy" | "cl_rebuy" => {}
            _ => return false,
        }
        let _ = args;
        true
    }

    /// Alive, in a buy zone and inside the buy time.
    fn can_buy(&mut self, slot: usize) -> bool {
        let Some(c) = self.clients[slot].as_ref() else {
            return false;
        };
        if !c.game.alive || !c.game.in_buy_zone {
            return false;
        }
        let buy_time = self.cfg.game.buy_time.max(MIN_BUY_TIME);
        let open = match self.rounds.phase {
            Phase::Waiting | Phase::Freeze { .. } => true,
            Phase::Live { until } => {
                let left = until
                    .saturating_duration_since(Instant::now())
                    .as_secs_f32();
                self.cfg.game.round_time - left <= buy_time
            }
            Phase::Over { .. } => false,
        };
        if !open {
            let msg = usermsg::text_msg(
                usermsg::Print::Center,
                "#Cant_buy",
                &[&format!("{}", buy_time as i32)],
            );
            self.send_to(slot, &msg);
        }
        open
    }

    fn open_buy_menu(&mut self, slot: usize, menu: BuyMenu) {
        let Some(c) = self.clients[slot].as_ref() else {
            return;
        };
        if !c.game.alive || !c.game.in_buy_zone {
            return;
        }
        let ct = c.game.team == Team::CounterTerrorist;
        let (vgui, text) = match menu {
            BuyMenu::Main => (28, "#Buy"),
            BuyMenu::Pistol => (29, if ct { "#CT_BuyPistol" } else { "#T_BuyPistol" }),
            BuyMenu::Shotgun => (30, "#BuyShotgun"),
            BuyMenu::Rifle => (31, if ct { "#CT_BuyRifle" } else { "#T_BuyRifle" }),
            BuyMenu::Smg => (
                32,
                if ct {
                    "#CT_BuySubMachineGun"
                } else {
                    "#T_BuySubMachineGun"
                },
            ),
            BuyMenu::MachineGun => (33, "#BuyMachineGun"),
            BuyMenu::Equipment => (34, if ct { "#CT_BuyItem" } else { "#T_BuyItem" }),
        };
        self.clients[slot].as_mut().unwrap().game.menu = Menu::Buy(menu);
        self.show_menu(slot, vgui, KEYS_ALL, text);
    }

    pub(super) fn buy_menu_select(&mut self, slot: usize, menu: BuyMenu, key: u32) {
        self.clients[slot].as_mut().unwrap().game.menu = Menu::None;
        if key == 10 {
            return;
        }
        let ct = self.clients[slot].as_ref().unwrap().game.team == Team::CounterTerrorist;
        match menu {
            BuyMenu::Main => match key {
                1 => self.open_buy_menu(slot, BuyMenu::Pistol),
                2 => self.open_buy_menu(slot, BuyMenu::Shotgun),
                3 => self.open_buy_menu(slot, BuyMenu::Smg),
                4 => self.open_buy_menu(slot, BuyMenu::Rifle),
                5 => self.open_buy_menu(slot, BuyMenu::MachineGun),
                6 => self.buy_ammo(slot, Slot::Primary, true),
                7 => self.buy_ammo(slot, Slot::Pistol, true),
                8 => self.open_buy_menu(slot, BuyMenu::Equipment),
                _ => {}
            },
            BuyMenu::Equipment => match key {
                1 => self.buy_vest(slot, false),
                2 => self.buy_vest(slot, true),
                3 => self.buy_grenade(slot, table::FLASHBANG),
                4 => self.buy_grenade(slot, table::HEGRENADE),
                5 => self.buy_grenade(slot, table::SMOKEGRENADE),
                6 if ct => self.buy_defuser(slot),
                _ => self.center_print(Some(slot), "Not available on this server yet"),
            },
            _ => {
                if let Some(name) = menu_weapon(menu, key, ct) {
                    self.buy_weapon(slot, name);
                }
            }
        }
    }

    fn buy_weapon(&mut self, slot: usize, name: &str) {
        if !self.can_buy(slot) {
            return;
        }
        let w = table::by_name(name).expect("aliases name real weapons");
        let c = self.clients[slot].as_ref().unwrap();
        if !allowed(c.game.team, w.name) {
            let msg = usermsg::text_msg(usermsg::Print::Center, "#Alias_Not_Avail", &[w.name]);
            self.send_to(slot, &msg);
            return;
        }
        if !table::PLAYABLE.contains(&w.id) {
            self.center_print(Some(slot), "This weapon is not available yet");
            return;
        }
        if c.weapons.has(w.id) {
            self.center_print(Some(slot), "#Cstrike_Already_Own_Weapon");
            return;
        }
        if c.game.money < w.price {
            self.not_enough_money(slot);
            return;
        }
        let auto_switch = self.userinfo_value(slot, "_cl_autowepswitch").as_deref() != Some("0");
        let time = self.game_time();
        if let Some(old) = self.clients[slot]
            .as_ref()
            .unwrap()
            .weapons
            .in_slot(w.slot())
        {
            self.drop_weapon(slot, Some(old), true);
        }
        let c = self.clients[slot].as_mut().unwrap();
        c.weapons.give(w.id, time, auto_switch);
        self.send_to(slot, &usermsg::byte_msg("WeapPickup", w.id));
        self.add_money(slot, -w.price);
    }

    fn buy_defuser(&mut self, slot: usize) {
        if !self.can_buy(slot) {
            return;
        }
        let c = self.clients[slot].as_ref().unwrap();
        if c.game.team != Team::CounterTerrorist {
            return;
        }
        if c.game.defuser {
            self.center_print(Some(slot), "#Already_Have_One");
            return;
        }
        if c.game.money < DEFUSER_PRICE {
            self.not_enough_money(slot);
            return;
        }
        self.clients[slot].as_mut().unwrap().game.defuser = true;
        self.send_to(slot, &usermsg::status_icon(true, "defuser", [0, 160, 0]));
        self.add_money(slot, -DEFUSER_PRICE);
    }

    fn buy_grenade(&mut self, slot: usize, id: u8) {
        if !self.can_buy(slot) {
            return;
        }
        let w = weapon(id).unwrap();
        let c = self.clients[slot].as_ref().unwrap();
        let full = table::ammo(w.ammo).is_some_and(|a| c.weapons.reserve(w.ammo) >= a.max);
        if full {
            self.center_print(Some(slot), "#Cannot_Carry_Anymore");
            return;
        }
        if c.game.money < w.price {
            self.not_enough_money(slot);
            return;
        }
        let time = self.game_time();
        let c = self.clients[slot].as_mut().unwrap();
        let new = !c.weapons.has(id);
        c.weapons.add_grenade(id, time);
        if new {
            self.send_to(slot, &usermsg::byte_msg("WeapPickup", id));
        }
        self.add_money(slot, -w.price);
    }

    /// One pack of ammo for the weapon in `slot`, or as many as fit with `fill`.
    fn buy_ammo(&mut self, slot: usize, which: Slot, fill: bool) {
        if !self.can_buy(slot) {
            return;
        }
        let Some(id) = self.clients[slot].as_ref().unwrap().weapons.in_slot(which) else {
            return;
        };
        let Some(ammo) = weapon(id).and_then(|w| table::ammo(w.ammo)) else {
            return;
        };
        let mut bought = false;
        loop {
            let c = self.clients[slot].as_mut().unwrap();
            if c.weapons.reserve(ammo.id) >= ammo.max {
                break;
            }
            if c.game.money < ammo.buy_price {
                if !bought {
                    self.not_enough_money(slot);
                }
                break;
            }
            c.weapons.add_ammo(ammo.id, ammo.buy_amount);
            self.add_money(slot, -ammo.buy_price);
            bought = true;
            if !fill {
                break;
            }
        }
    }

    fn buy_vest(&mut self, slot: usize, helmet: bool) {
        if !self.can_buy(slot) {
            return;
        }
        let c = self.clients[slot].as_ref().unwrap();
        let (full, has_helmet) = (c.game.armor >= 100, c.game.helmet);
        let (price, note) = match (helmet, full, has_helmet) {
            (false, true, _) => {
                self.center_print(Some(slot), "#Already_Have_Kevlar");
                return;
            }
            (false, false, _) => (VEST_PRICE, None),
            (true, true, true) => {
                self.center_print(Some(slot), "#Already_Have_Kevlar_Helmet");
                return;
            }
            (true, true, false) => (HELMET_PRICE, Some("#Already_Have_Kevlar_Bought_Helmet")),
            (true, false, true) => (VEST_PRICE, Some("#Already_Have_Helmet_Bought_Kevlar")),
            (true, false, false) => (VEST_HELMET_PRICE, None),
        };
        if c.game.money < price {
            self.not_enough_money(slot);
            return;
        }
        if let Some(note) = note {
            self.center_print(Some(slot), note);
        }
        let c = self.clients[slot].as_mut().unwrap();
        c.game.armor = 100;
        c.game.helmet |= helmet;
        let mut msg = usermsg::battery(100);
        msg.extend(usermsg::byte_msg("ArmorType", u8::from(c.game.helmet)));
        self.send_to(slot, &msg);
        self.add_money(slot, -price);
    }

    fn not_enough_money(&mut self, slot: usize) {
        self.center_print(Some(slot), "#Not_Enough_Money");
        self.send_to(slot, &UserMsg::new("BlinkAcct").byte(2).finish());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_name_real_weapons() {
        for (_, name) in ALIASES {
            assert!(table::by_name(name).is_some(), "{name}");
        }
        assert_eq!(menu_weapon(BuyMenu::Rifle, 2, false), Some("ak47"));
        assert_eq!(menu_weapon(BuyMenu::Rifle, 3, true), Some("m4a1"));
        assert_eq!(menu_weapon(BuyMenu::Pistol, 9, true), None);
        assert!(!allowed(Team::Terrorist, "m4a1"));
        assert!(allowed(Team::Terrorist, "awp"));
    }
}
