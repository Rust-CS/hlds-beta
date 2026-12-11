//! `armoury_entity`: weapons and gear placed by the mapper, taken by walking over them.

use goldsrc_physics::{Ignore, PM_NORMAL, PlayerHull, PlayerHulls, Vec3, player_trace};

use super::Server;
use crate::client::Stage;
use crate::signon::{self, ItemView};
use crate::usermsg;
use crate::weapons::CHAN_ITEM;
use crate::weapons::table::{self, Slot};

const MINS: Vec3 = [-16.0, -16.0, 0.0];
const MAXS: Vec3 = [16.0, 16.0, 16.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gear {
    /// Weapon name and the reserve ammo that comes with it.
    Gun(&'static str, i32),
    Grenade(&'static str),
    Kevlar,
    Assault,
}

/// By the map's `item` key.
const ITEMS: [(&str, Gear); 19] = [
    ("models/w_mp5.mdl", Gear::Gun("mp5navy", 60)),
    ("models/w_tmp.mdl", Gear::Gun("tmp", 60)),
    ("models/w_p90.mdl", Gear::Gun("p90", 50)),
    ("models/w_mac10.mdl", Gear::Gun("mac10", 60)),
    ("models/w_ak47.mdl", Gear::Gun("ak47", 60)),
    ("models/w_sg552.mdl", Gear::Gun("sg552", 60)),
    ("models/w_m4a1.mdl", Gear::Gun("m4a1", 60)),
    ("models/w_aug.mdl", Gear::Gun("aug", 60)),
    ("models/w_scout.mdl", Gear::Gun("scout", 30)),
    ("models/w_g3sg1.mdl", Gear::Gun("g3sg1", 30)),
    ("models/w_awp.mdl", Gear::Gun("awp", 20)),
    ("models/w_m3.mdl", Gear::Gun("m3", 24)),
    ("models/w_xm1014.mdl", Gear::Gun("xm1014", 24)),
    ("models/w_m249.mdl", Gear::Gun("m249", 60)),
    ("models/w_flashbang.mdl", Gear::Grenade("flashbang")),
    ("models/w_hegrenade.mdl", Gear::Grenade("hegrenade")),
    ("models/w_kevlar.mdl", Gear::Kevlar),
    ("models/w_assault.mdl", Gear::Assault),
    ("models/w_smokegrenade.mdl", Gear::Grenade("smokegrenade")),
];

pub const ARMOUR_MODELS: [&str; 2] = ["models/w_kevlar.mdl", "models/w_assault.mdl"];

#[derive(Debug, Clone)]
pub(super) struct Armoury {
    item: usize,
    origin: Vec3,
    yaw: f32,
    initial: u32,
    count: u32,
}

impl Server {
    pub(super) fn first_armoury_entity(&self) -> usize {
        self.first_hostage_entity() + self.hostage_count()
    }

    pub(super) fn armoury_map_start(&mut self) {
        let physents = self.world.physents();
        let mut list = Vec::new();
        for e in &self.world.entities {
            if e.classname() != Some("armoury_entity") {
                continue;
            }
            let item = e
                .get("item")
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if item >= ITEMS.len() {
                continue;
            }
            let count = e
                .get("count")
                .and_then(|v| v.trim().parse::<i32>().ok())
                .unwrap_or(0)
                .max(1) as u32;
            let v: Vec<f32> = e
                .get("origin")
                .unwrap_or("")
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect();
            if v.len() != 3 {
                continue;
            }
            let mut origin = [v[0], v[1], v[2]];
            let tr = player_trace(
                &physents,
                &PlayerHulls::default(),
                PlayerHull::Point,
                origin,
                [origin[0], origin[1], origin[2] - 256.0],
                PM_NORMAL,
                Ignore::None,
            );
            if !tr.startsolid && tr.fraction < 1.0 {
                origin = tr.endpos;
            }
            let yaw = e
                .get("angles")
                .and_then(|s| s.split_whitespace().nth(1)?.parse().ok())
                .or_else(|| e.get("angle").and_then(|s| s.trim().parse().ok()))
                .unwrap_or(0.0);
            list.push(Armoury {
                item,
                origin,
                yaw,
                initial: count,
                count,
            });
        }
        drop(physents);
        self.armoury = list;
    }

    pub(super) fn armoury_round_restart(&mut self) {
        for a in &mut self.armoury {
            a.count = a.initial;
        }
    }

    pub(super) fn armoury_views(&self) -> Vec<ItemView> {
        let first = self.first_armoury_entity();
        self.armoury
            .iter()
            .enumerate()
            .filter(|(_, a)| a.count > 0)
            .map(|(i, a)| ItemView {
                num: first + i,
                modelindex: signon::model_index(&self.world, ITEMS[a.item].0),
                origin: a.origin,
                angles: [0.0, a.yaw, 0.0],
                movetype: 0,
                solid: signon::SOLID_TRIGGER,
                ..Default::default()
            })
            .collect()
    }

    pub(super) fn armoury_tick(&mut self) {
        for i in 0..self.armoury.len() {
            if self.armoury[i].count == 0 {
                continue;
            }
            let (lo, hi) = {
                let o = self.armoury[i].origin;
                (
                    std::array::from_fn::<f32, 3, _>(|k| o[k] + MINS[k]),
                    std::array::from_fn::<f32, 3, _>(|k| o[k] + MAXS[k]),
                )
            };
            let toucher = self.clients.iter().position(|c| {
                c.as_ref()
                    .filter(|c| c.stage == Stage::InGame && c.game.alive)
                    .is_some_and(|c| {
                        let p = &c.player;
                        (0..3).all(|k| {
                            p.origin[k] + p.mins[k] <= hi[k] && p.origin[k] + p.maxs[k] >= lo[k]
                        })
                    })
            });
            if let Some(slot) = toucher
                && self.armoury_take(i, slot)
            {
                self.armoury[i].count -= 1;
            }
        }
    }

    fn armoury_take(&mut self, i: usize, slot: usize) -> bool {
        let time = self.game_time();
        let auto_switch = self.userinfo_value(slot, "_cl_autowepswitch").as_deref() != Some("0");
        let Some(c) = self.clients[slot].as_mut() else {
            return false;
        };
        match ITEMS[self.armoury[i].item].1 {
            Gear::Gun(name, ammo) => {
                let w = table::by_name(name).unwrap();
                if c.weapons.in_slot(Slot::Primary).is_some() || !table::PLAYABLE.contains(&w.id) {
                    return false;
                }
                c.weapons.give(w.id, time, auto_switch);
                c.weapons.add_ammo(w.ammo, ammo);
                self.send_to(slot, &usermsg::byte_msg("WeapPickup", w.id));
                self.emit_sound(slot, "items/gunpickup2.wav", CHAN_ITEM, 1.0, 0.8, 100);
            }
            Gear::Grenade(name) => {
                let w = table::by_name(name).unwrap();
                let new = !c.weapons.has(w.id);
                if !c.weapons.add_grenade(w.id, time) {
                    return false;
                }
                if new {
                    self.send_to(slot, &usermsg::byte_msg("WeapPickup", w.id));
                }
                self.emit_sound(slot, "items/gunpickup2.wav", CHAN_ITEM, 1.0, 0.8, 100);
            }
            gear @ (Gear::Kevlar | Gear::Assault) => {
                let helmet = gear == Gear::Assault;
                if c.game.armor >= 100 && (c.game.helmet || !helmet) {
                    return false;
                }
                c.game.armor = 100;
                c.game.helmet |= helmet;
                let item = if helmet {
                    "item_assaultsuit"
                } else {
                    "item_kevlar"
                };
                let mut msg = usermsg::battery(100);
                msg.extend(usermsg::UserMsg::new("ItemPickup").string(item).finish());
                msg.extend(usermsg::byte_msg("ArmorType", u8::from(c.game.helmet)));
                self.send_to(slot, &msg);
                self.emit_sound(slot, "items/ammopickup2.wav", CHAN_ITEM, 1.0, 0.8, 100);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_names_a_real_weapon() {
        for (model, gear) in ITEMS {
            assert!(model.starts_with("models/w_"));
            if let Gear::Gun(name, _) | Gear::Grenade(name) = gear {
                assert!(table::by_name(name).is_some(), "{name}");
            }
        }
    }
}
