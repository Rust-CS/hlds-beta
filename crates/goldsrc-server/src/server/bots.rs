use std::time::{Duration, Instant};

use goldsrc_physics::{Ignore, PM_NORMAL, PlayerHull, PlayerHulls, Vec3, player_trace};

use super::{Server, log};
use crate::client::Client;
use crate::game::{Team, class_model};
use crate::world::Placement;

pub(super) const RESPAWN_DELAY: Duration = Duration::from_secs(3);

impl Server {
    pub(super) fn add_fake_clients(&mut self) {
        let count = usize::from(self.cfg.server.fake_clients);
        let now = Instant::now();
        // Allocate from the end so network clients can use the lowest slots.
        for (number, slot) in (0..self.clients.len()).rev().take(count).enumerate() {
            let team = if number % 2 == 0 {
                Team::Terrorist
            } else {
                Team::CounterTerrorist
            };
            let mut bot = Client::new_bot(self.next_user_id, format!("Bot {:02}", number + 1), now);
            self.next_user_id += 1;
            bot.game.team = team;
            bot.game.model = class_model(team, 5, number);
            let userinfo = std::mem::take(&mut bot.userinfo);
            bot.set_userinfo(userinfo);
            self.clients[slot] = Some(bot);
        }
        self.spawn_fake_clients();
    }

    pub(super) fn spawn_fake_clients(&mut self) {
        let slots: Vec<_> = self
            .playing()
            .filter(|(_, c)| c.is_bot())
            .map(|(slot, _)| slot)
            .collect();
        for &slot in &slots {
            self.spawn_player(slot);
        }
        if !slots.is_empty() {
            let alive = slots
                .iter()
                .filter(|&&slot| self.clients[slot].as_ref().unwrap().game.alive)
                .count();
            log(format_args!(
                "spawned {alive}/{} stationary bots",
                slots.len()
            ));
        }
    }

    pub(super) fn respawn_fake_clients(&mut self, now: Instant) {
        for slot in 0..self.clients.len() {
            if let Some(c) = &mut self.clients[slot]
                && c.bot_respawn_at.is_some_and(|at| now >= at)
            {
                c.bot_respawn_at = None;
                self.spawn_player(slot);
            }
        }
    }

    /// Maps with enough authored spawns keep one of each team's spots free for
    /// humans. Smaller maps leave their authored spawns to humans entirely.
    pub(super) fn bot_spawn(
        &self,
        team: Team,
        occupied: &[Vec3],
        slot: usize,
    ) -> Option<Placement> {
        let anchors = self.world.team_spawns(team);
        if self.world.spawns.len() >= usize::from(self.cfg.server.max_players)
            && let Some((&reserved, candidates)) = anchors.split_first()
            && !candidates.is_empty()
            && let Some(&spawn) = (0..candidates.len())
                .map(|i| candidates[(i + slot) % candidates.len()])
                .find(|spawn| {
                    clear_of_player(spawn.origin, reserved.origin)
                        && occupied.iter().all(|&p| clear_of_player(spawn.origin, p))
                })
        {
            return Some(spawn);
        }
        self.nearby_spawn(team, occupied, slot)
    }

    /// Grounded, clear positions near the team's spawns.
    pub(super) fn nearby_spawn(
        &self,
        team: Team,
        occupied: &[Vec3],
        slot: usize,
    ) -> Option<Placement> {
        let anchors = self.world.team_spawns(team);
        let physents = self.world.physents();
        let hulls = PlayerHulls::default();
        for radius in 1_i32..=7 {
            for i in 0..anchors.len() {
                let anchor = anchors[(slot + i) % anchors.len()];
                for dx in -radius..=radius {
                    for dy in -radius..=radius {
                        if dx.abs().max(dy.abs()) != radius {
                            continue;
                        }
                        let x = anchor.origin[0] + 48.0 * dx as f32;
                        let y = anchor.origin[1] + 48.0 * dy as f32;
                        let z = anchor.origin[2];
                        let floor = player_trace(
                            &physents,
                            &hulls,
                            PlayerHull::Standing,
                            [x, y, z + 54.0],
                            [x, y, z - 72.0],
                            PM_NORMAL,
                            Ignore::None,
                        );
                        if floor.startsolid || floor.fraction == 1.0 || floor.plane.normal[2] < 0.7
                        {
                            continue;
                        }
                        let origin = floor.endpos;
                        if occupied
                            .iter()
                            .chain(self.world.spawns.iter().map(|p| &p.origin))
                            .all(|p| clear_of_player(origin, *p))
                        {
                            return Some(Placement {
                                origin,
                                angles: anchor.angles,
                                team,
                            });
                        }
                    }
                }
            }
        }
        None
    }
}

pub(super) fn clear_of_player(a: Vec3, b: Vec3) -> bool {
    (a[0] - b[0]).abs() > 34.0 || (a[1] - b[1]).abs() > 34.0 || (a[2] - b[2]).abs() > 74.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::combat::Hit;

    #[test]
    fn dust2_has_98_separate_stationary_targets_that_can_be_killed() {
        let Some(server) = super::super::test_map_server("de_dust2") else {
            return;
        };
        let mut cfg = server.cfg;
        cfg.server.max_players = 100;
        cfg.server.fake_clients = 98;
        let mut server = Server::bind(cfg).unwrap();
        assert!(server.clients[0].is_none() && server.clients[1].is_none());
        assert_eq!(server.info().bots, 98);
        let bots: Vec<_> = server
            .playing()
            .map(|(slot, c)| {
                assert!(c.is_bot() && c.game.alive, "{}", c.name);
                assert!(!c.timed_out(Instant::now() + Duration::from_secs(120)));
                (slot, c.player.origin)
            })
            .collect();
        assert_eq!(bots.len(), 98);
        for (i, &(_, origin)) in bots.iter().enumerate() {
            assert!(
                bots[..i]
                    .iter()
                    .all(|&(_, other)| clear_of_player(origin, other))
            );
        }
        assert!(server.frame(Instant::now()).is_empty());
        let poses = server.current_poses();
        let (victim, origin) = bots[0];
        let center = [origin[0], origin[1], origin[2] + 4.0];
        let from = [center[0] + 25.0, center[1], center[2]];
        let hit = server.trace_bullet(&poses, &[], from, center);
        let (slot, group) = hit.player.expect("shot hits the bot");
        assert_eq!(slot, victim);
        assert!(server.hurt(
            victim,
            &Hit {
                attacker: None,
                damage: 500.0,
                hitgroup: group,
                armor_ratio: 0.5,
                weapon: "ak47",
                from,
                bullet: true,
            }
        ));
        assert!(!server.clients[victim].as_ref().unwrap().game.alive);
        server.respawn_fake_clients(Instant::now() + RESPAWN_DELAY);
        assert!(server.clients[victim].as_ref().unwrap().game.alive);
        server.change_map("de_dust2").unwrap();
        assert_eq!(
            server
                .playing()
                .filter(|(_, c)| c.is_bot() && c.game.alive)
                .count(),
            98
        );
    }
}
