//! Weapons lying in the world: thrown by `drop`, dropped on death or when
//! buying over an owned one, picked up by walking over them.

use std::time::{Duration, Instant};

use goldsrc_physics::{
    Ignore, PM_NORMAL, PlayerHull, PlayerHulls, Vec3, angle_vectors, player_trace,
};

use super::Server;
use crate::client::Stage;
use crate::signon::{self, ItemView};
use crate::usermsg;
use crate::weapons::Gun;
use crate::weapons::table::{self, Slot, weapon};

pub(super) const MAX_ITEMS: usize = 64;
const LIFETIME: Duration = Duration::from_secs(300);
const THROW_SPEED: f32 = 400.0;
/// The thrower cannot catch their own weapon straight away.
const OWNER_DELAY: Duration = Duration::from_millis(500);
const TOUCH_MARGIN: f32 = 8.0;

#[derive(Debug, Clone)]
pub struct Item {
    pub gun: Gun,
    pub origin: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub on_ground: bool,
    pub owner: Option<usize>,
    pub dropped: Instant,
}

impl Server {
    pub(super) fn first_item_entity(&self) -> usize {
        self.cfg.server.max_players as usize + 1 + self.world.networked_brushes().count()
    }

    pub(super) fn item_views(&self) -> Vec<ItemView> {
        let first = self.first_item_entity();
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let item = item.as_ref()?;
                let w = weapon(item.gun.id)?;
                Some(ItemView {
                    num: first + i,
                    modelindex: signon::model_index(
                        &self.world,
                        &if w.id == table::C4 {
                            "models/w_backpack.mdl".to_string()
                        } else {
                            format!("models/w_{}.mdl", w.model)
                        },
                    ),
                    origin: item.origin,
                    angles: [0.0, item.yaw, 0.0],
                    movetype: signon::MOVETYPE_TOSS,
                    solid: signon::SOLID_TRIGGER,
                    sequence: 0,
                    framerate: 0.0,
                    owner: 0,
                    ..Default::default()
                })
            })
            .collect()
    }

    /// Throws `id` (or the active weapon) out of the player's hands.
    pub(super) fn drop_weapon(&mut self, slot: usize, id: Option<u8>, thrown: bool) -> bool {
        let time = self.game_time();
        let Some(c) = self.clients[slot].as_mut().filter(|c| c.game.alive) else {
            return false;
        };
        let Some(id) = id.or(c.weapons.active) else {
            return false;
        };
        if !weapon(id).is_some_and(|w| matches!(w.slot(), Slot::Primary | Slot::Pistol | Slot::C4))
        {
            return false;
        }
        let Some(gun) = c.weapons.remove(id, time) else {
            return false;
        };
        if id == table::C4 {
            c.weapons.ammo[14] = 0;
        }
        let p = &c.player;
        let [fwd, ..] = angle_vectors([0.0, p.angles[1], 0.0]);
        let speed = if thrown { THROW_SPEED } else { 0.0 };
        let item = Item {
            gun,
            origin: std::array::from_fn(|i| p.origin[i] + fwd[i] * 10.0),
            velocity: std::array::from_fn(|i| p.velocity[i] + fwd[i] * speed),
            yaw: p.angles[1],
            on_ground: false,
            owner: Some(slot),
            dropped: Instant::now(),
        };
        let at = item.origin;
        let free = self.items.iter().position(Option::is_none);
        match free {
            Some(i) => self.items[i] = Some(item),
            None if self.items.len() < MAX_ITEMS => self.items.push(Some(item)),
            None => {
                let oldest = (0..self.items.len())
                    .min_by_key(|&i| self.items[i].as_ref().map(|it| it.dropped))
                    .unwrap();
                self.items[oldest] = Some(item);
            }
        }
        if id == table::C4 {
            self.bomb_dropped(slot, at);
        }
        true
    }

    /// On death the primary goes, or the pistol if there is none.
    pub(super) fn drop_on_death(&mut self, slot: usize) {
        self.drop_live_grenade(slot);
        let Some(c) = self.clients[slot].as_ref() else {
            return;
        };
        let inv = &c.weapons;
        let bomb = inv.has(table::C4);
        if let Some(id) = inv.in_slot(Slot::Primary).or(inv.in_slot(Slot::Pistol)) {
            self.drop_weapon(slot, Some(id), false);
        }
        if bomb {
            self.drop_weapon(slot, Some(table::C4), false);
        }
    }

    pub(super) fn clear_items(&mut self) {
        self.items.clear();
    }

    pub(super) fn items_tick(&mut self, dt: f32) {
        let gravity = self.world.move_vars.gravity;
        let physents = self.world.physents();
        let now = Instant::now();
        for slot in self.items.iter_mut() {
            let Some(item) = slot.as_mut() else { continue };
            if now.duration_since(item.dropped) > LIFETIME {
                *slot = None;
                continue;
            }
            if item.on_ground {
                continue;
            }
            item.velocity[2] -= gravity * dt;
            let end = std::array::from_fn(|i| item.origin[i] + item.velocity[i] * dt);
            let tr = player_trace(
                &physents,
                &PlayerHulls::default(),
                PlayerHull::Point,
                item.origin,
                end,
                PM_NORMAL,
                Ignore::None,
            );
            if tr.startsolid {
                item.on_ground = true;
                item.velocity = [0.0; 3];
                continue;
            }
            item.origin = tr.endpos;
            if tr.fraction < 1.0 {
                let n = tr.plane.normal;
                if n[2] > 0.7 {
                    item.on_ground = true;
                    item.velocity = [0.0; 3];
                } else {
                    let into = (0..3).map(|i| item.velocity[i] * n[i]).sum::<f32>();
                    for (v, n) in item.velocity.iter_mut().zip(n) {
                        *v -= n * into;
                    }
                }
            }
        }
        self.pick_up_items(now);
    }

    fn pick_up_items(&mut self, now: Instant) {
        let time = self.game_time();
        for i in 0..self.items.len() {
            let Some(item) = self.items[i].as_ref().filter(|it| it.on_ground) else {
                continue;
            };
            let Some(w) = weapon(item.gun.id) else {
                continue;
            };
            let taker = self.clients.iter().enumerate().find_map(|(slot, c)| {
                let c = c
                    .as_ref()
                    .filter(|c| c.stage == Stage::InGame && c.game.alive)?;
                if item.owner == Some(slot) && now.duration_since(item.dropped) < OWNER_DELAY {
                    return None;
                }
                let p = &c.player;
                let inside = (0..3).all(|k| {
                    item.origin[k] >= p.origin[k] + p.mins[k] - TOUCH_MARGIN
                        && item.origin[k] <= p.origin[k] + p.maxs[k] + TOUCH_MARGIN
                });
                let allowed = w.id != table::C4 || c.game.team == crate::game::Team::Terrorist;
                (inside && allowed && c.weapons.in_slot(w.slot()).is_none()).then_some(slot)
            });
            let Some(slot) = taker else { continue };
            let item = self.items[i].take().unwrap();
            let auto_switch =
                self.userinfo_value(slot, "_cl_autowepswitch").as_deref() != Some("0");
            let c = self.clients[slot].as_mut().unwrap();
            if w.id == table::C4 {
                c.weapons.add_ammo(14, 1);
            }
            c.weapons.insert(item.gun, time, auto_switch);
            if w.id == table::C4 {
                self.bomb_picked_up(slot);
            }
            self.send_to(slot, &usermsg::byte_msg("WeapPickup", w.id));
            self.emit_sound(
                slot,
                "items/gunpickup2.wav",
                crate::weapons::CHAN_ITEM,
                1.0,
                0.8,
                100,
            );
        }
    }

    /// `drop [weapon_name]`.
    pub(super) fn drop_command(&mut self, slot: usize, args: &[String]) {
        let id = args.get(1).and_then(|n| table::by_name(n)).map(|w| w.id);
        self.drop_weapon(slot, id, true);
    }
}
