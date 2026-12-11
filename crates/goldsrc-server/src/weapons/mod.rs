//! Weapons as the client predicts them: every command runs the same think,
//! with the same timers and the same shared random seed, so the server and
//! the shooter's client agree on ammo, timing and spread.

mod c4;
pub mod grenade;
mod guns;
pub mod random;
pub mod table;

use goldsrc_physics::movement::{FL_DUCKING, IN_ATTACK, IN_ATTACK2, IN_RELOAD};
use goldsrc_physics::{PlayerState, Vec3, angle_vectors};

use random::shared_float;
use table::{
    AK47, AUG, AWP, Bullet, DEAGLE, ELITE, FAMAS, FIVESEVEN, G3SG1, GLOCK18, KNIFE, M4A1, P228,
    SCOUT, SG550, SG552, Slot, USP, weapon,
};

const DEPLOY_TIME: f32 = 0.75;
const IDLE_AFTER_DEPLOY: f32 = 1.5;
const IDLE_INTERVAL: f32 = 20.0;
const DEFAULT_FOV: u8 = 90;

pub const STATE_USP_SILENCED: i32 = 1;
pub const STATE_GLOCK_BURST: i32 = 2;
pub const STATE_M4A1_SILENCED: i32 = 4;
pub const STATE_ELITE_LEFT: i32 = 8;
pub const STATE_FAMAS_BURST: i32 = 16;

pub const CHAN_WEAPON: u8 = 1;
pub const CHAN_ITEM: u8 = 3;

/// One owned weapon and the timers the client predicts for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Gun {
    pub id: u8,
    pub clip: i32,
    /// Seconds until the next primary / secondary attack and idle animation.
    pub next_primary: f32,
    pub next_secondary: f32,
    pub next_idle: f32,
    pub in_reload: bool,
    pub shots: i32,
    /// Game time of the last pistol shot.
    pub last_fire: f32,
    pub accuracy: f32,
    pub state: i32,
    pub swing: i32,
    delay_fire: bool,
    decrease_shots_at: f32,
    /// Side the recoil drifts to: true is right.
    drift_right: bool,
    burst_left: i32,
    burst_at: f32,
    resume_zoom: Option<u8>,
    /// Shotgun reload step: 0 idle, 1 between shells, 2 shell going in.
    pub special_reload: u8,
    pub next_reload: f32,
    famas_shoot: f32,
    famas_count: i32,
    burst_spread: f32,
    /// Grenades: game time of the pin pull (0 idle) and of the release
    /// (-1 idle, 0 still held).
    pub start_throw: f32,
    pub release_throw: f32,
    arming: bool,
    placed: bool,
    armed_at: f32,
}

impl Gun {
    fn new(id: u8) -> Self {
        let clip = weapon(id).map_or(-1, |w| w.clip);
        Self {
            id,
            clip,
            next_primary: 0.0,
            next_secondary: 0.0,
            next_idle: 0.0,
            in_reload: false,
            shots: 0,
            last_fire: 0.0,
            accuracy: table::base_accuracy(id),
            state: 0,
            swing: 0,
            delay_fire: false,
            decrease_shots_at: 0.0,
            drift_right: false,
            burst_left: 0,
            burst_at: 0.0,
            resume_zoom: None,
            special_reload: 0,
            next_reload: 0.0,
            famas_shoot: 0.0,
            famas_count: 0,
            burst_spread: 0.0,
            start_throw: 0.0,
            release_throw: -1.0,
            arming: false,
            placed: false,
            armed_at: 0.0,
        }
    }

    fn silenced(&self) -> bool {
        match self.id {
            USP => self.state & STATE_USP_SILENCED != 0,
            M4A1 => self.state & STATE_M4A1_SILENCED != 0,
            _ => false,
        }
    }

    fn has_secondary(&self) -> bool {
        matches!(
            self.id,
            KNIFE | GLOCK18 | USP | M4A1 | AWP | FAMAS | SG552 | AUG | SCOUT | G3SG1 | SG550
        )
    }
}

/// Arguments of the gun's client event, for the other players.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EventArgs {
    pub fparam1: f32,
    pub fparam2: f32,
    pub iparam1: i32,
    pub iparam2: i32,
    pub bparam1: bool,
    pub bparam2: bool,
    pub angles: Vec3,
    /// Only for events without an invoking entity.
    pub origin: Vec3,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub weapon: u8,
    pub src: Vec3,
    pub dir: Vec3,
    pub distance: f32,
    pub penetration: i32,
    pub bullet: Bullet,
    pub damage: i32,
    pub range_mod: f32,
    pub event_name: Option<&'static str>,
    pub event: EventArgs,
}

/// A shotgun blast: pellets without penetration, damage falling off with range.
#[derive(Debug, Clone, PartialEq)]
pub struct Pellets {
    pub weapon: u8,
    pub src: Vec3,
    pub dirs: Vec<Vec3>,
    pub distance: f32,
    pub event: EventArgs,
}

/// What a knife trace in front of the player found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KnifeTarget {
    Nothing,
    /// A brush entity (index into the world's brushes) or the world itself.
    Wall(Option<usize>),
    /// Slot, body part and the victim's yaw (for backstabs).
    Player(usize, u8, f32),
    /// Hostage index and body part.
    Hostage(usize, u8),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Shot(Shot),
    StabHostage {
        hostage: usize,
        hitgroup: u8,
        damage: f32,
    },
    StabBrush {
        brush: usize,
        damage: f32,
    },
    Pellets(Pellets),
    Stab {
        victim: usize,
        hitgroup: u8,
        damage: f32,
    },
    Sound {
        sample: &'static str,
        channel: u8,
        volume: f32,
        attenuation: f32,
        pitch: u8,
    },
    Center(&'static str),
    Throw {
        weapon: u8,
        src: Vec3,
        velocity: Vec3,
    },
    Reloading,
    /// Progress bar seconds, 0 to hide it.
    BarTime(i16),
    Plant,
    /// Clip, active weapon or zoom changed: resend CurWeapon / SetFOV.
    Hud,
}

/// The command a weapon think runs on.
pub struct Input {
    pub buttons: u16,
    pub seed: u32,
    /// Game time of this command.
    pub time: f32,
    pub dt: f32,
    pub can_shoot: bool,
    pub in_bomb_zone: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inventory {
    pub guns: Vec<Gun>,
    pub active: Option<u8>,
    pub last: Option<u8>,
    /// Reserve ammo by ammo id.
    pub ammo: [i32; 16],
    pub next_attack: f32,
    pub weaponanim: i32,
    pub fov: u8,
    pub suit: bool,
    rng: u32,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            guns: Vec::new(),
            active: None,
            last: None,
            ammo: [0; 16],
            next_attack: 0.0,
            weaponanim: 0,
            fov: DEFAULT_FOV,
            suit: false,
            rng: 0x2545_f491,
        }
    }
}

impl Inventory {
    pub fn clear(&mut self) {
        let rng = self.rng;
        *self = Self {
            rng,
            ..Self::default()
        };
    }

    pub fn has(&self, id: u8) -> bool {
        self.guns.iter().any(|g| g.id == id)
    }

    pub fn gun(&self, id: u8) -> Option<&Gun> {
        self.guns.iter().find(|g| g.id == id)
    }

    fn gun_mut(&mut self, id: u8) -> Option<&mut Gun> {
        self.guns.iter_mut().find(|g| g.id == id)
    }

    pub fn active_gun(&self) -> Option<&Gun> {
        self.gun(self.active?)
    }

    pub fn in_slot(&self, slot: Slot) -> Option<u8> {
        self.guns
            .iter()
            .map(|g| g.id)
            .find(|&id| weapon(id).is_some_and(|w| w.slot() == slot))
    }

    /// The `weapons` bitmask the HUD draws the inventory from.
    pub fn bits(&self) -> u32 {
        let owned = self.guns.iter().fold(0, |b, g| b | 1 << g.id);
        if self.suit {
            owned | table::SUIT_BIT
        } else {
            owned
        }
    }

    pub fn reserve(&self, ammo: u8) -> i32 {
        self.ammo.get(usize::from(ammo)).copied().unwrap_or(0)
    }

    /// Adds up to `amount` rounds, capped at the ammo's carry limit.
    /// Returns how many were added.
    pub fn add_ammo(&mut self, ammo: u8, amount: i32) -> i32 {
        let Some(info) = table::ammo(ammo) else {
            return 0;
        };
        let slot = &mut self.ammo[usize::from(ammo)];
        let added = amount.min(info.max - *slot).max(0);
        *slot += added;
        added
    }

    /// Adds a weapon with a full clip. Returns false if already owned.
    /// `auto_switch` deploys it when it outweighs the active weapon.
    pub fn give(&mut self, id: u8, time: f32, auto_switch: bool) -> bool {
        self.insert(Gun::new(id), time, auto_switch)
    }

    /// Adds a weapon as it is (a picked-up gun keeps its clip).
    pub fn insert(&mut self, mut gun: Gun, time: f32, auto_switch: bool) -> bool {
        let id = gun.id;
        if self.has(id) || weapon(id).is_none() {
            return false;
        }
        gun.in_reload = false;
        gun.burst_left = 0;
        gun.resume_zoom = None;
        gun.famas_shoot = 0.0;
        gun.special_reload = 0;
        self.guns.push(gun);
        let heavier = match self.active.and_then(weapon) {
            None => true,
            Some(current) => auto_switch && weapon(id).unwrap().weight > current.weight,
        };
        if heavier {
            self.select(id, time);
        }
        true
    }

    /// Takes a weapon away; the best remaining one is deployed if it was active.
    pub fn remove(&mut self, id: u8, time: f32) -> Option<Gun> {
        let index = self.guns.iter().position(|g| g.id == id)?;
        let gun = self.guns.remove(index);
        if self.last == Some(id) {
            self.last = None;
        }
        if self.active == Some(id) {
            self.active = None;
            if let Some(best) = self.best() {
                self.select(best, time);
            }
        }
        Some(gun)
    }

    fn best(&self) -> Option<u8> {
        [Slot::Primary, Slot::Pistol, Slot::Knife]
            .into_iter()
            .find_map(|s| self.in_slot(s))
    }

    /// `weapon_<name>`: holster the current weapon and deploy `id`.
    pub fn select(&mut self, id: u8, time: f32) -> bool {
        if !self.has(id) || self.active == Some(id) {
            return false;
        }
        if let Some(current) = self.active {
            let gun = self.gun_mut(current).unwrap();
            gun.in_reload = false;
            gun.arming = false;
            gun.start_throw = 0.0;
            gun.release_throw = -1.0;
            self.last = Some(current);
            let spent =
                grenade::is_grenade(current) && self.reserve(weapon(current).unwrap().ammo) <= 0;
            if spent {
                self.guns.retain(|g| g.id != current);
                self.last = None;
            }
        }
        self.active = Some(id);
        self.deploy(time);
        true
    }

    /// `lastinv`.
    pub fn select_last(&mut self, time: f32) -> bool {
        match self.last.filter(|&l| self.has(l) && Some(l) != self.active) {
            Some(last) => self.select(last, time),
            None => {
                let other = [Slot::Primary, Slot::Pistol, Slot::Knife]
                    .into_iter()
                    .filter_map(|s| self.in_slot(s))
                    .find(|&id| Some(id) != self.active);
                other.is_some_and(|id| self.select(id, time))
            }
        }
    }

    fn deploy(&mut self, time: f32) {
        let Some(id) = self.active else { return };
        self.fov = DEFAULT_FOV;
        self.next_attack = DEPLOY_TIME;
        let gun = self.gun_mut(id).unwrap();
        gun.next_idle = IDLE_AFTER_DEPLOY;
        gun.decrease_shots_at = time;
        if let Some(acc) = table::deploy_accuracy(id) {
            gun.accuracy = acc;
        }
        if table::deploy_resets_shots(id) {
            gun.shots = 0;
        }
        gun.delay_fire = false;
        gun.resume_zoom = None;
        gun.burst_left = 0;
        gun.famas_shoot = 0.0;
        gun.famas_count = 0;
        gun.release_throw = -1.0;
        if id == ELITE && gun.clip & 1 == 0 {
            gun.state |= STATE_ELITE_LEFT;
        }
        let silenced = gun.silenced();
        let sniper_delay = match id {
            AWP => Some(1.45),
            SCOUT => Some(1.25),
            _ => None,
        };
        if let Some(delay) = sniper_delay {
            gun.next_primary = delay;
            gun.next_secondary = 1.0;
            self.next_attack = delay;
        }
        self.weaponanim = table::anims(id, silenced).draw;
    }

    /// Player speed with the active weapon (zoomed snipers are slower).
    pub fn max_speed(&self) -> f32 {
        if self.arming() {
            return 1.0;
        }
        match self.active.and_then(weapon) {
            Some(w) if matches!(w.id, AWP | G3SG1 | SG550) && self.fov < DEFAULT_FOV => 150.0,
            Some(w) if w.id == SCOUT && self.fov < DEFAULT_FOV => 220.0,
            Some(w) => w.max_speed,
            None => 250.0,
        }
    }

    /// The weapon part of one usercmd, after the player moved. `knife_trace`
    /// looks for something to hit between two points.
    pub fn think(
        &mut self,
        input: &Input,
        player: &mut PlayerState,
        knife_trace: &mut dyn FnMut(Vec3, Vec3) -> KnifeTarget,
        out: &mut Vec<Effect>,
    ) {
        if self.next_attack <= 0.0 {
            self.item_post_frame(input, player, knife_trace, out);
        }
        self.decay(input.dt);
    }

    fn decay(&mut self, dt: f32) {
        for g in &mut self.guns {
            g.next_primary = (g.next_primary - dt).max(-1.0);
            g.next_secondary = (g.next_secondary - dt).max(-0.001);
            if g.next_idle != 1000.0 {
                g.next_idle = (g.next_idle - dt).max(-0.001);
            }
            g.next_reload = (g.next_reload - dt).max(-0.001);
        }
        self.next_attack = (self.next_attack - dt).max(-0.001);
    }

    fn item_post_frame(
        &mut self,
        input: &Input,
        player: &mut PlayerState,
        knife_trace: &mut dyn FnMut(Vec3, Vec3) -> KnifeTarget,
        out: &mut Vec<Effect>,
    ) {
        let Some(id) = self.active else { return };
        let now = input.time;
        let mut buttons = input.buttons;
        let gun = self.gun(id).unwrap();
        if !gun.has_secondary() {
            buttons &= !IN_ATTACK2;
        }

        if id == GLOCK18 && gun.burst_left > 0 && now >= gun.burst_at {
            self.glock_burst_round(player, input.seed, out);
        }
        if id == FAMAS {
            self.famas_round(input, player, out);
        }
        let gun = self.gun_mut(id).unwrap();
        if gun.next_primary <= 0.0
            && let Some(fov) = gun.resume_zoom.take()
        {
            self.fov = fov;
            out.push(Effect::Hud);
        }

        let gun = self.gun_mut(id).unwrap();
        if gun.in_reload {
            let max = weapon(id).unwrap().clip;
            let ammo = weapon(id).unwrap().ammo;
            let reserve = self.ammo[usize::from(ammo)];
            let gun = self.gun_mut(id).unwrap();
            let n = (max - gun.clip).min(reserve).max(0);
            gun.clip += n;
            gun.in_reload = false;
            self.ammo[usize::from(ammo)] -= n;
            out.push(Effect::Hud);
        }

        let gun = self.gun(id).unwrap();
        let has_clip = gun.clip >= 0 && gun.famas_shoot == 0.0;
        if buttons & IN_ATTACK2 != 0 && gun.next_secondary <= 0.0 {
            self.secondary_attack(id, player, knife_trace, out);
        } else if buttons & IN_ATTACK != 0 && gun.next_primary <= 0.0 {
            if input.can_shoot {
                self.primary_attack(id, input, player, knife_trace, out);
            }
        } else if buttons & IN_RELOAD != 0 && has_clip && !gun.in_reload && gun.next_primary < 0.0 {
            self.reload(id, out);
            if table::is_shotgun(id) {
                self.idle(id, out);
            }
        } else if buttons & (IN_ATTACK | IN_ATTACK2) == 0 {
            let gun = self.gun_mut(id).unwrap();
            if std::mem::take(&mut gun.delay_fire) {
                gun.shots = gun.shots.min(15);
                gun.decrease_shots_at = now + 0.4;
            }
            if table::is_pistol(id) {
                gun.shots = 0;
            } else if gun.shots > 0 && gun.decrease_shots_at < now {
                gun.shots -= 1;
                gun.decrease_shots_at = now + 0.0225;
            }
            if has_clip && gun.clip == 0 && gun.next_primary < 0.0 && self.reload(id, out) {
                return;
            }
            self.idle(id, out);
            if grenade::is_grenade(id) {
                self.grenade_idle(id, input, player, out);
            }
            if id == table::C4 {
                self.c4_idle(out);
            }
        } else {
            self.idle(id, out);
        }
    }

    fn idle(&mut self, id: u8, out: &mut Vec<Effect>) {
        if grenade::is_grenade(id) {
            return;
        }
        if table::is_shotgun(id) {
            return self.shotgun_idle(id, out);
        }
        let gun = self.gun_mut(id).unwrap();
        if gun.next_idle > 0.0 {
            return;
        }
        let (anim, next) = match id {
            P228 | FIVESEVEN | ELITE | SCOUT | G3SG1 | SG550 if gun.clip == 0 => return,
            P228 | FIVESEVEN => (0, 3.0625),
            ELITE => (i32::from(gun.clip == 1), 60.0),
            SCOUT | G3SG1 | SG550 => (0, 60.0),
            _ => (table::anims(id, gun.silenced()).idle, IDLE_INTERVAL),
        };
        gun.next_idle = next;
        self.weaponanim = anim;
    }

    fn reload(&mut self, id: u8, out: &mut Vec<Effect>) -> bool {
        if table::is_shotgun(id) {
            return self.shotgun_reload(id, out);
        }
        let w = weapon(id).unwrap();
        let reserve = self.reserve(w.ammo);
        let gun = self.gun(id).unwrap();
        if reserve <= 0 || gun.clip >= w.clip || gun.in_reload {
            return false;
        }
        let t = table::reload_time(id);
        if self.fov < DEFAULT_FOV {
            match id {
                AWP => self.fov = DEFAULT_FOV,
                SCOUT | G3SG1 | SG550 => {
                    self.fov = 15;
                    self.sniper_zoom(id, out);
                }
                SG552 | AUG => {
                    self.fov = DEFAULT_FOV;
                    self.gun_mut(id).unwrap().next_secondary = 0.3;
                }
                _ => {}
            }
        }
        self.next_attack = t;
        let gun = self.gun_mut(id).unwrap();
        gun.in_reload = true;
        gun.next_idle = t + 0.5;
        if let Some(acc) = table::reload_accuracy(id) {
            gun.accuracy = acc;
        }
        gun.shots = 0;
        gun.delay_fire = false;
        let silenced = gun.silenced();
        self.weaponanim = table::anims(id, silenced).reload;
        out.push(Effect::Reloading);
        out.push(Effect::Hud);
        true
    }

    fn secondary_attack(
        &mut self,
        id: u8,
        player: &mut PlayerState,
        knife_trace: &mut dyn FnMut(Vec3, Vec3) -> KnifeTarget,
        out: &mut Vec<Effect>,
    ) {
        match id {
            KNIFE => self.knife(player, true, knife_trace, out),
            GLOCK18 => {
                let gun = self.gun_mut(id).unwrap();
                gun.state ^= STATE_GLOCK_BURST;
                gun.next_secondary = 0.3;
                out.push(Effect::Center(if gun.state & STATE_GLOCK_BURST != 0 {
                    "#Switch_To_BurstFire"
                } else {
                    "#Switch_To_SemiAuto"
                }));
            }
            USP | M4A1 => {
                let (bit, attach, detach, delay) = if id == USP {
                    (STATE_USP_SILENCED, 7, 15, 3.0)
                } else {
                    (STATE_M4A1_SILENCED, 6, 13, 2.0)
                };
                let gun = self.gun_mut(id).unwrap();
                gun.state ^= bit;
                let on = gun.state & bit != 0;
                gun.next_secondary = delay;
                gun.next_idle = delay;
                gun.next_primary = delay;
                self.weaponanim = if on { attach } else { detach };
            }
            AWP => {
                self.fov = match self.fov {
                    90 => 40,
                    40 => 10,
                    _ => 90,
                };
                self.gun_mut(id).unwrap().next_secondary = 0.3;
                out.push(Effect::Sound {
                    sample: "weapons/zoom.wav",
                    channel: CHAN_ITEM,
                    volume: 0.2,
                    attenuation: 2.4,
                    pitch: 100,
                });
                out.push(Effect::Hud);
            }
            FAMAS => {
                let gun = self.gun_mut(id).unwrap();
                gun.state ^= STATE_FAMAS_BURST;
                gun.next_secondary = 0.3;
                out.push(Effect::Center(if gun.state & STATE_FAMAS_BURST != 0 {
                    "#Switch_To_BurstFire"
                } else {
                    "#Switch_To_FullAuto"
                }));
            }
            SG552 | AUG => {
                self.fov = if self.fov == DEFAULT_FOV {
                    55
                } else {
                    DEFAULT_FOV
                };
                self.gun_mut(id).unwrap().next_secondary = 0.3;
                out.push(Effect::Hud);
            }
            SCOUT | G3SG1 | SG550 => self.sniper_zoom(id, out),
            _ => {}
        }
    }

    fn primary_attack(
        &mut self,
        id: u8,
        input: &Input,
        player: &mut PlayerState,
        knife_trace: &mut dyn FnMut(Vec3, Vec3) -> KnifeTarget,
        out: &mut Vec<Effect>,
    ) {
        let speed = player.velocity[0].hypot(player.velocity[1]);
        let air = !player.on_ground();
        let ducking = player.flags & FL_DUCKING != 0;
        let now = input.time;
        match id {
            KNIFE => self.knife(player, false, knife_trace, out),
            AK47 | M4A1 => self.rifle(id, speed, air, ducking, input, player, out),
            P228 | ELITE | FIVESEVEN => self.new_pistol(id, input, player, out),
            SCOUT | G3SG1 | SG550 => self.sniper(id, input, player, out),
            id if grenade::is_grenade(id) => self.pull_pin(id, now),
            table::C4 => self.c4_attack(input, player, out),
            id if table::is_shotgun(id) => self.shotgun_fire(id, input, player, out),
            id if guns::is_auto(id) => self.auto_fire(id, input, player, out),
            GLOCK18 | USP | DEAGLE => {
                let gun = self.gun(id).unwrap();
                let burst = id == GLOCK18 && gun.state & STATE_GLOCK_BURST != 0;
                let silenced = gun.silenced();
                let (k1, k2, min, max, spreads, cycle) = match id {
                    GLOCK18 if burst => (0.325, 0.275, 0.6, 0.9, [1.2, 0.185, 0.095, 0.3], 0.5),
                    GLOCK18 => (0.325, 0.275, 0.6, 0.9, [1.0, 0.165, 0.075, 0.1], 0.15),
                    USP if silenced => (0.3, 0.275, 0.6, 0.92, [1.3, 0.25, 0.125, 0.15], 0.15),
                    USP => (0.3, 0.275, 0.6, 0.92, [1.2, 0.225, 0.08, 0.1], 0.15),
                    _ => (0.4, 0.35, 0.55, 0.9, [1.5, 0.25, 0.115, 0.13], 0.225),
                };
                let base = if air {
                    spreads[0]
                } else if speed > 0.0 {
                    spreads[1]
                } else if ducking {
                    spreads[2]
                } else {
                    spreads[3]
                };
                let gun = self.gun_mut(id).unwrap();
                let spread = base * (1.0 - gun.accuracy);
                if !burst {
                    gun.shots += 1;
                    if gun.shots > 1 {
                        return;
                    }
                }
                if gun.last_fire != 0.0 {
                    gun.accuracy =
                        (gun.accuracy - (k1 - (now - gun.last_fire)) * k2).clamp(min, max);
                }
                gun.last_fire = now;
                if !self.take_round(id, out) {
                    return;
                }
                let (damage, range_mod, distance, pen, bullet) = match id {
                    GLOCK18 => (25, 0.75, 8192.0, 1, Bullet::Mm9),
                    USP if silenced => (30, 0.79, 4096.0, 1, Bullet::Acp45),
                    USP => (34, 0.79, 4096.0, 1, Bullet::Acp45),
                    _ => (54, 0.81, 4096.0, 2, Bullet::Ae50),
                };
                let punch = player.punchangle;
                let clip_empty = self.gun(id).unwrap().clip == 0;
                let mut shot = self.aim(
                    id, player, input.seed, spread, distance, pen, bullet, damage, range_mod,
                );
                shot.event.iparam1 = (punch[0] * 100.0) as i32;
                shot.event.iparam2 = if id == USP {
                    0
                } else {
                    (punch[1] * 100.0) as i32
                };
                shot.event.bparam1 = clip_empty;
                shot.event.bparam2 = id == USP && silenced;
                out.push(Effect::Shot(shot));
                let gun = self.gun_mut(id).unwrap();
                gun.next_primary = cycle;
                gun.next_idle = match id {
                    GLOCK18 => 2.5,
                    USP => 2.0,
                    _ => 1.8,
                };
                if burst {
                    gun.burst_left = 2;
                    gun.burst_at = now + 0.1;
                }
                if id != GLOCK18 {
                    player.punchangle[0] -= 2.0;
                }
            }
            AWP => {
                let zoomed = self.fov < DEFAULT_FOV;
                let mut spread = if air {
                    0.85
                } else if speed > 140.0 {
                    0.25
                } else if speed > 10.0 {
                    0.1
                } else if ducking {
                    0.0
                } else {
                    0.001
                };
                if !zoomed {
                    spread += 0.08;
                }
                if zoomed {
                    self.gun_mut(id).unwrap().resume_zoom = Some(self.fov);
                    self.fov = DEFAULT_FOV;
                    out.push(Effect::Hud);
                }
                if !self.take_round(id, out) {
                    return;
                }
                let punch = (player.punchangle[0] * 100.0) as i32;
                let mut shot = self.aim(
                    id,
                    player,
                    input.seed,
                    spread,
                    8192.0,
                    3,
                    Bullet::Magnum338,
                    115,
                    0.99,
                );
                shot.event.iparam1 = punch;
                shot.event.iparam2 = punch;
                out.push(Effect::Shot(shot));
                let gun = self.gun_mut(id).unwrap();
                gun.next_primary = 1.45;
                gun.next_idle = 2.0;
                player.punchangle[0] -= 2.0;
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rifle(
        &mut self,
        id: u8,
        speed: f32,
        air: bool,
        ducking: bool,
        input: &Input,
        player: &mut PlayerState,
        out: &mut Vec<Effect>,
    ) {
        let gun = self.gun(id).unwrap();
        let acc = gun.accuracy;
        let silenced = gun.silenced();
        let (add, air_k, move_k, still_k) = if id == AK47 {
            (0.04, 0.4, 0.07, 0.0275)
        } else if silenced {
            (0.035, 0.4, 0.07, 0.025)
        } else {
            (0.035, 0.4, 0.07, 0.02)
        };
        let spread = if air {
            add + air_k * acc
        } else if speed > 140.0 {
            add + move_k * acc
        } else {
            still_k * acc
        };
        let (divisor, base, cap) = if id == AK47 {
            (200, 0.35, 1.25)
        } else {
            (220, 0.3, 1.0)
        };
        let gun = self.gun_mut(id).unwrap();
        gun.delay_fire = true;
        gun.shots += 1;
        gun.accuracy = ((gun.shots * gun.shots * gun.shots / divisor) as f32 + base).min(cap);
        if !self.take_round(id, out) {
            return;
        }
        let (damage, range_mod, bullet) = match (id, silenced) {
            (AK47, _) => (36, 0.98, Bullet::Nato762),
            (_, true) => (33, 0.95, Bullet::Nato556),
            _ => (32, 0.97, Bullet::Nato556),
        };
        let punch = player.punchangle;
        let mut shot = self.aim(
            id, player, input.seed, spread, 8192.0, 2, bullet, damage, range_mod,
        );
        shot.event.iparam1 = (punch[0] * 100.0) as i32;
        shot.event.iparam2 = (punch[1] * 100.0) as i32;
        shot.event.bparam1 = id == M4A1 && silenced;
        out.push(Effect::Shot(shot));
        let gun = self.gun_mut(id).unwrap();
        gun.next_primary = if id == AK47 { 0.0955 } else { 0.0875 };
        gun.next_idle = if id == AK47 { 1.9 } else { 1.5 };

        let kick = match (id, speed > 0.0, air, ducking) {
            (AK47, true, _, _) => [1.5, 0.45, 0.225, 0.05, 6.5, 2.5, 7.0],
            (AK47, _, true, _) => [2.0, 1.0, 0.5, 0.35, 9.0, 6.0, 5.0],
            (AK47, _, _, true) => [0.9, 0.35, 0.15, 0.025, 5.5, 1.5, 9.0],
            (AK47, ..) => [1.0, 0.375, 0.175, 0.0375, 5.75, 1.75, 8.0],
            (_, true, _, _) => [1.0, 0.45, 0.28, 0.045, 3.75, 3.0, 7.0],
            (_, _, true, _) => [1.2, 0.5, 0.23, 0.15, 5.5, 3.5, 6.0],
            (_, _, _, true) => [0.6, 0.3, 0.2, 0.0125, 3.25, 2.0, 7.0],
            _ => [0.65, 0.35, 0.25, 0.015, 3.5, 2.25, 7.0],
        };
        self.kick_back(id, player, kick);
    }

    fn kick_back(&mut self, id: u8, player: &mut PlayerState, k: [f32; 7]) {
        let [
            up_base,
            lat_base,
            up_mod,
            lat_mod,
            up_max,
            lat_max,
            dir_change,
        ] = k;
        let flip = self.random(dir_change as u32 + 1) == 0;
        let gun = self.gun_mut(id).unwrap();
        let shots = gun.shots as f32;
        let (up, lat) = if gun.shots == 1 {
            (up_base, lat_base)
        } else {
            (up_base + shots * up_mod, lat_base + shots * lat_mod)
        };
        let p = &mut player.punchangle;
        p[0] = (p[0] - up).max(-up_max);
        if gun.drift_right {
            p[1] = (p[1] + lat).min(lat_max);
        } else {
            p[1] = (p[1] - lat).max(-lat_max);
        }
        if flip {
            gun.drift_right = !gun.drift_right;
        }
    }

    fn glock_burst_round(&mut self, player: &mut PlayerState, seed: u32, out: &mut Vec<Effect>) {
        let gun = self.gun_mut(GLOCK18).unwrap();
        gun.burst_left -= 1;
        gun.burst_at += 0.1;
        if !self.take_round(GLOCK18, &mut Vec::new()) {
            self.gun_mut(GLOCK18).unwrap().burst_left = 0;
            return;
        }
        let punch = player.punchangle;
        let clip_empty = self.gun(GLOCK18).unwrap().clip == 0;
        let mut shot = self.aim(GLOCK18, player, seed, 0.05, 8192.0, 1, Bullet::Mm9, 25, 0.9);
        shot.event.iparam1 = (punch[0] * 10000.0) as i32;
        shot.event.iparam2 = (punch[1] * 10000.0) as i32;
        shot.event.bparam1 = clip_empty;
        out.push(Effect::Shot(shot));
    }

    /// Uses one round, or clicks if the clip is empty.
    fn take_round(&mut self, id: u8, out: &mut Vec<Effect>) -> bool {
        let pistol = table::is_pistol(id);
        let gun = self.gun_mut(id).unwrap();
        if gun.clip <= 0 {
            gun.next_primary = 0.2;
            out.push(Effect::Sound {
                sample: if pistol {
                    "weapons/dryfire_pistol.wav"
                } else {
                    "weapons/dryfire_rifle.wav"
                },
                channel: CHAN_WEAPON,
                volume: 0.8,
                attenuation: 0.8,
                pitch: 100,
            });
            return false;
        }
        gun.clip -= 1;
        out.push(Effect::Hud);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn aim(
        &self,
        id: u8,
        player: &PlayerState,
        seed: u32,
        spread: f32,
        distance: f32,
        penetration: i32,
        bullet: Bullet,
        damage: i32,
        range_mod: f32,
    ) -> Shot {
        let angles = std::array::from_fn(|i| player.v_angle[i] + player.punchangle[i]);
        let [fwd, right, up] = angle_vectors(angles);
        let x = shared_float(seed, -0.5, 0.5) + shared_float(seed + 1, -0.5, 0.5);
        let y = shared_float(seed + 2, -0.5, 0.5) + shared_float(seed + 3, -0.5, 0.5);
        let dir = std::array::from_fn(|i| fwd[i] + x * spread * right[i] + y * spread * up[i]);
        Shot {
            weapon: id,
            src: eye(player),
            dir,
            distance,
            penetration,
            bullet,
            damage,
            range_mod,
            event_name: table::event_name(id),
            event: EventArgs {
                fparam1: x * spread,
                fparam2: y * spread,
                ..Default::default()
            },
        }
    }

    fn knife(
        &mut self,
        player: &PlayerState,
        stab: bool,
        trace: &mut dyn FnMut(Vec3, Vec3) -> KnifeTarget,
        out: &mut Vec<Effect>,
    ) {
        let [fwd, ..] = angle_vectors(player.v_angle);
        let src = eye(player);
        let range = if stab { 32.0 } else { 48.0 };
        let end = std::array::from_fn(|i| src[i] + fwd[i] * range);
        let target = trace(src, end);
        let pick = self.random(4) as usize;
        let gun = self.gun_mut(KNIFE).unwrap();
        let hit = target != KnifeTarget::Nothing;
        let anim;
        let sample = if stab {
            gun.next_primary = if hit { 1.1 } else { 1.0 };
            gun.next_secondary = gun.next_primary;
            anim = if hit { 4 } else { 5 };
            match target {
                KnifeTarget::Nothing => {
                    ["weapons/knife_slash1.wav", "weapons/knife_slash2.wav"][pick % 2]
                }
                KnifeTarget::Wall(_) => "weapons/knife_hitwall1.wav",
                KnifeTarget::Player(..) | KnifeTarget::Hostage(..) => "weapons/knife_stab.wav",
            }
        } else {
            anim = 6 + gun.swing % 2;
            gun.swing += 1;
            gun.next_primary = if hit { 0.4 } else { 0.35 };
            gun.next_secondary = 0.5;
            gun.next_idle = 2.0;
            match target {
                KnifeTarget::Nothing => {
                    ["weapons/knife_slash1.wav", "weapons/knife_slash2.wav"][pick % 2]
                }
                KnifeTarget::Wall(_) => "weapons/knife_hitwall1.wav",
                KnifeTarget::Player(..) | KnifeTarget::Hostage(..) => KNIFE_HITS[pick],
            }
        };
        self.weaponanim = anim;
        out.push(Effect::Sound {
            sample,
            channel: CHAN_WEAPON,
            volume: 1.0,
            attenuation: 0.8,
            pitch: 94,
        });
        if let KnifeTarget::Wall(Some(brush)) = target {
            let damage = if stab { 65.0 } else { 15.0 };
            out.push(Effect::StabBrush { brush, damage });
        }
        if let KnifeTarget::Hostage(hostage, hitgroup) = target {
            out.push(Effect::StabHostage {
                hostage,
                hitgroup,
                damage: if stab { 65.0 } else { 15.0 },
            });
        }
        if let KnifeTarget::Player(victim, hitgroup, victim_yaw) = target {
            let mut damage = if stab { 65.0 } else { 15.0 };
            if stab {
                let (sy, cy) = victim_yaw.to_radians().sin_cos();
                let len = fwd[0].hypot(fwd[1]).max(1e-6);
                if (fwd[0] * cy + fwd[1] * sy) / len > 0.8 {
                    damage *= 3.0;
                }
            }
            out.push(Effect::Stab {
                victim,
                hitgroup,
                damage,
            });
        }
    }

    /// The engine RNG (not the shared seed): recoil side, sound variants.
    fn random(&mut self, n: u32) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng % n.max(1)
    }
}

const KNIFE_HITS: [&str; 4] = [
    "weapons/knife_hit1.wav",
    "weapons/knife_hit2.wav",
    "weapons/knife_hit3.wav",
    "weapons/knife_hit4.wav",
];

/// Horizontal speed, in the air, ducking.
fn motion(p: &PlayerState) -> (f32, bool, bool) {
    (
        p.velocity[0].hypot(p.velocity[1]),
        !p.on_ground(),
        p.flags & FL_DUCKING != 0,
    )
}

pub fn eye(p: &PlayerState) -> Vec3 {
    std::array::from_fn(|i| p.origin[i] + p.view_ofs[i])
}

/// The standard round-start kit.
pub fn give_spawn_loadout(inv: &mut Inventory, terrorist: bool, time: f32) {
    inv.clear();
    inv.suit = true;
    inv.give(KNIFE, time, false);
    if terrorist {
        inv.give(GLOCK18, time, true);
        inv.add_ammo(10, 40);
    } else {
        inv.give(USP, time, true);
        inv.add_ammo(6, 24);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing() -> PlayerState {
        let mut p = PlayerState::spawned([0.0; 3], [0.0; 3]);
        p.flags |= goldsrc_physics::movement::FL_ONGROUND;
        p
    }

    fn run(
        inv: &mut Inventory,
        p: &mut PlayerState,
        buttons: u16,
        ms: u32,
        t: &mut f32,
    ) -> Vec<Effect> {
        let mut out = Vec::new();
        for _ in 0..ms / 10 {
            *t += 0.01;
            let input = Input {
                buttons,
                seed: 1,
                time: *t,
                dt: 0.01,
                can_shoot: true,
                in_bomb_zone: true,
            };
            inv.think(&input, p, &mut |_, _| KnifeTarget::Nothing, &mut out);
        }
        out
    }

    fn shots(e: &[Effect]) -> usize {
        e.iter().filter(|e| matches!(e, Effect::Shot(_))).count()
    }

    #[test]
    fn loadout_deploys_the_pistol() {
        let mut inv = Inventory::default();
        give_spawn_loadout(&mut inv, false, 0.0);
        assert_eq!(inv.active, Some(USP));
        assert_eq!(inv.reserve(6), 24);
        assert_eq!(inv.bits() & (1 << KNIFE), 1 << KNIFE);
        assert_eq!(inv.weaponanim, 14);
    }

    #[test]
    fn pistol_needs_a_trigger_release() {
        let mut inv = Inventory::default();
        give_spawn_loadout(&mut inv, true, 0.0);
        let mut p = standing();
        let mut t = 0.0;
        run(&mut inv, &mut p, 0, 1000, &mut t);
        let held = run(&mut inv, &mut p, IN_ATTACK, 1000, &mut t);
        assert_eq!(shots(&held), 1);
        run(&mut inv, &mut p, 0, 100, &mut t);
        assert_eq!(shots(&run(&mut inv, &mut p, IN_ATTACK, 20, &mut t)), 1);
        assert_eq!(inv.gun(GLOCK18).unwrap().clip, 18);
    }

    #[test]
    fn rifle_empties_and_reloads() {
        let mut inv = Inventory::default();
        inv.give(AK47, 0.0, true);
        inv.add_ammo(2, 90);
        let mut p = standing();
        let mut t = 0.0;
        run(&mut inv, &mut p, 0, 1000, &mut t);
        let fired = run(&mut inv, &mut p, IN_ATTACK, 4000, &mut t);
        assert_eq!(shots(&fired), 30);
        assert!(p.punchangle[0] < 0.0);
        run(&mut inv, &mut p, 0, 3000, &mut t);
        assert_eq!(inv.gun(AK47).unwrap().clip, 30);
        assert_eq!(inv.reserve(2), 60);
    }

    #[test]
    fn spread_is_deterministic() {
        let mut inv = Inventory::default();
        inv.give(AK47, 0.0, true);
        let mut p = standing();
        let a = inv.aim(AK47, &p, 77, 0.1, 8192.0, 2, Bullet::Nato762, 36, 0.98);
        p.punchangle = [0.0; 3];
        let b = inv.aim(AK47, &p, 77, 0.1, 8192.0, 2, Bullet::Nato762, 36, 0.98);
        assert_eq!(a, b);
        assert!(a.event.fparam1.abs() <= 0.1);
    }

    fn armed(id: u8, ammo: u8, reserve: i32) -> (Inventory, PlayerState, f32) {
        let mut inv = Inventory::default();
        inv.give(id, 0.0, true);
        inv.add_ammo(ammo, reserve);
        let mut p = standing();
        let mut t = 0.0;
        run(&mut inv, &mut p, 0, 2000, &mut t);
        (inv, p, t)
    }

    #[test]
    fn every_buyable_gun_fires() {
        for id in table::PLAYABLE {
            let w = weapon(id).unwrap();
            if w.slot() == Slot::Knife {
                continue;
            }
            let (mut inv, mut p, mut t) = armed(id, w.ammo, 200);
            let out = run(&mut inv, &mut p, IN_ATTACK, 30, &mut t);
            let fired = out
                .iter()
                .any(|e| matches!(e, Effect::Shot(_) | Effect::Pellets(_)));
            assert!(fired, "{} did not fire", w.name);
            assert_eq!(inv.gun(id).unwrap().clip, w.clip - 1, "{}", w.name);
        }
    }

    #[test]
    fn famas_burst_is_three_rounds() {
        let (mut inv, mut p, mut t) = armed(FAMAS, 4, 90);
        run(&mut inv, &mut p, IN_ATTACK2, 10, &mut t);
        run(&mut inv, &mut p, 0, 500, &mut t);
        assert_ne!(inv.gun(FAMAS).unwrap().state & STATE_FAMAS_BURST, 0);
        let out = run(&mut inv, &mut p, IN_ATTACK, 300, &mut t);
        assert_eq!(shots(&out), 3);
        assert_eq!(inv.gun(FAMAS).unwrap().clip, 22);
        assert_eq!(
            inv.reserve(4),
            88,
            "the original burst also eats reserve rounds"
        );
    }

    #[test]
    fn elite_alternates_hands() {
        let (mut inv, mut p, mut t) = armed(ELITE, 10, 60);
        let mut names = Vec::new();
        for _ in 0..4 {
            for e in run(&mut inv, &mut p, IN_ATTACK, 10, &mut t) {
                if let Effect::Shot(s) = e {
                    names.push(s.event_name.unwrap());
                }
            }
            run(&mut inv, &mut p, 0, 300, &mut t);
        }
        assert_eq!(names.len(), 4);
        assert_ne!(names[0], names[1]);
        assert_eq!(names[0], names[2]);
    }

    #[test]
    fn shotgun_reloads_shell_by_shell() {
        let (mut inv, mut p, mut t) = armed(table::M3, 5, 32);
        let out = run(&mut inv, &mut p, IN_ATTACK, 2000, &mut t);
        let blasts: Vec<_> = out
            .iter()
            .filter_map(|e| match e {
                Effect::Pellets(b) => Some(b),
                _ => None,
            })
            .collect();
        assert_eq!(blasts.len(), 3);
        assert_eq!(blasts[0].dirs.len(), 9);
        assert_eq!(inv.gun(table::M3).unwrap().clip, 5);
        run(&mut inv, &mut p, 0, 1000, &mut t);
        assert_eq!(
            inv.gun(table::M3).unwrap().clip,
            5,
            "no auto reload with shells left"
        );
        run(&mut inv, &mut p, IN_RELOAD, 20, &mut t);
        run(&mut inv, &mut p, 0, 1050, &mut t);
        assert_eq!(
            inv.gun(table::M3).unwrap().clip,
            6,
            "one shell after start + 0.45 s"
        );
        run(&mut inv, &mut p, 0, 3000, &mut t);
        assert_eq!(inv.gun(table::M3).unwrap().clip, 8);
        assert_eq!(inv.reserve(5), 29);
        assert_eq!(inv.gun(table::M3).unwrap().special_reload, 0);
    }

    #[test]
    fn scout_zoom_comes_back_after_the_shot() {
        let (mut inv, mut p, mut t) = armed(SCOUT, 2, 30);
        run(&mut inv, &mut p, IN_ATTACK2, 10, &mut t);
        assert_eq!(inv.fov, 40);
        assert_eq!(inv.max_speed(), 220.0);
        run(&mut inv, &mut p, 0, 400, &mut t);
        run(&mut inv, &mut p, IN_ATTACK, 10, &mut t);
        assert_eq!(inv.fov, 90);
        run(&mut inv, &mut p, 0, 1400, &mut t);
        assert_eq!(inv.fov, 40);
    }

    #[test]
    fn smg_sprays_its_clip() {
        let (mut inv, mut p, mut t) = armed(table::MP5NAVY, 10, 120);
        let out = run(&mut inv, &mut p, IN_ATTACK, 3000, &mut t);
        assert_eq!(shots(&out), 30);
        assert!(inv.gun(table::MP5NAVY).unwrap().accuracy <= 0.75);
    }

    #[test]
    fn grenade_is_thrown_on_release_after_the_pin() {
        let mut inv = Inventory::default();
        give_spawn_loadout(&mut inv, true, 0.0);
        inv.add_grenade(table::HEGRENADE, 0.0);
        inv.add_grenade(table::FLASHBANG, 0.0);
        let mut p = standing();
        let mut t = 0.0;
        run(&mut inv, &mut p, 0, 1000, &mut t);
        inv.select(table::HEGRENADE, t);
        run(&mut inv, &mut p, 0, 1000, &mut t);
        let throws = |e: &[Effect]| {
            e.iter()
                .filter(|e| matches!(e, Effect::Throw { .. }))
                .count()
        };
        assert_eq!(throws(&run(&mut inv, &mut p, IN_ATTACK, 10, &mut t)), 0);
        assert_eq!(inv.weaponanim, 1);
        let out = run(&mut inv, &mut p, 0, 600, &mut t);
        assert_eq!(throws(&out), 1, "thrown half a second after the pull");
        if let Some(Effect::Throw { velocity, .. }) =
            out.iter().find(|e| matches!(e, Effect::Throw { .. }))
        {
            assert!((velocity[0] - 600.0 * 10f32.to_radians().cos()).abs() < 1.0);
        }
        run(&mut inv, &mut p, 0, 2000, &mut t);
        assert!(!inv.has(table::HEGRENADE), "the last grenade is gone");
        assert_eq!(inv.active, Some(GLOCK18));
    }

    #[test]
    fn bomb_plants_after_three_seconds_of_holding() {
        let mut inv = Inventory::default();
        give_spawn_loadout(&mut inv, true, 0.0);
        inv.add_ammo(14, 1);
        inv.give(table::C4, 0.0, false);
        let mut p = standing();
        let mut t = 0.0;
        inv.select(table::C4, t);
        run(&mut inv, &mut p, 0, 1000, &mut t);
        let out = run(&mut inv, &mut p, IN_ATTACK, 1000, &mut t);
        assert!(out.contains(&Effect::BarTime(3)));
        assert_eq!(inv.max_speed(), 1.0);
        let out = run(&mut inv, &mut p, 0, 10, &mut t);
        assert!(out.contains(&Effect::BarTime(0)), "letting go cancels");
        run(&mut inv, &mut p, 0, 1500, &mut t);
        let out = run(&mut inv, &mut p, IN_ATTACK, 3500, &mut t);
        assert!(out.contains(&Effect::Plant));
        assert!(!inv.has(table::C4));
        assert_eq!(inv.reserve(14), 0);
    }

    #[test]
    fn quick_switch_works_after_the_last_grenade() {
        let mut inv = Inventory::default();
        give_spawn_loadout(&mut inv, false, 0.0);
        inv.add_grenade(table::HEGRENADE, 0.0);
        let mut p = standing();
        let mut t = 0.0;
        inv.select(table::HEGRENADE, t);
        run(&mut inv, &mut p, 0, 1000, &mut t);
        run(&mut inv, &mut p, IN_ATTACK, 600, &mut t);
        run(&mut inv, &mut p, 0, 2000, &mut t);
        assert!(!inv.has(table::HEGRENADE));
        assert_eq!(inv.active, Some(table::USP));
        assert!(inv.select_last(t));
        assert_eq!(inv.active, Some(table::KNIFE));
        assert!(inv.select_last(t));
        assert_eq!(inv.active, Some(table::USP));
    }
}
