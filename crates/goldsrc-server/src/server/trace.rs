//! Bullet traces: the world and brushes by BSP, players by the hitboxes of
//! their model, or by height bands when the model is not installed.

use std::time::{Duration, Instant};

use goldsrc_physics::{Ignore, PM_NORMAL, PlayerHull, PlayerHulls, Vec3, player_trace};

use super::Server;
use super::combat::HitGroup;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BulletHit {
    pub end: Vec3,
    /// Share of the segment travelled.
    pub fraction: f32,
    /// The player hit, if the trace stopped on one.
    pub player: Option<(usize, HitGroup)>,
    /// The brush entity the trace stopped on.
    pub brush: Option<usize>,
    pub hostage: Option<(usize, HitGroup)>,
}

/// Where along `start + t * delta` (t in 0..=1) the segment enters the box, if it does.
pub fn segment_box(start: Vec3, delta: Vec3, mins: Vec3, maxs: Vec3) -> Option<f32> {
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for i in 0..3 {
        if delta[i].abs() < 1e-6 {
            if start[i] < mins[i] || start[i] > maxs[i] {
                return None;
            }
            continue;
        }
        let a = (mins[i] - start[i]) / delta[i];
        let b = (maxs[i] - start[i]) / delta[i];
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        lo = lo.max(a);
        hi = hi.min(b);
        if lo > hi {
            return None;
        }
    }
    Some(lo)
}

/// Body part from the hit height above the player's origin.
pub fn hitgroup_at(z: f32, ducked: bool) -> HitGroup {
    let [head, chest, stomach] = if ducked {
        [8.0, -4.0, -10.0]
    } else {
        [20.0, 4.0, -6.0]
    };
    if z >= head {
        HitGroup::Head
    } else if z >= chest {
        HitGroup::Chest
    } else if z >= stomach {
        HitGroup::Stomach
    } else {
        HitGroup::LeftLeg
    }
}

/// Where a player stood, for rewinding shots to what the shooter saw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub origin: Vec3,
    pub yaw: f32,
    pub ducked: bool,
    pub mins: Vec3,
    pub maxs: Vec3,
}

const HISTORY: Duration = Duration::from_secs(1);
const MAX_UNLAG: Duration = Duration::from_millis(500);

fn lerp_pose(a: &Pose, b: &Pose, f: f32) -> Pose {
    let mix = |x: Vec3, y: Vec3| std::array::from_fn(|i| x[i] + (y[i] - x[i]) * f);
    let mut turn = b.yaw - a.yaw;
    turn -= 360.0 * (turn / 360.0).round();
    let near = if f < 0.5 { a } else { b };
    Pose {
        origin: mix(a.origin, b.origin),
        yaw: a.yaw + turn * f,
        ducked: near.ducked,
        mins: near.mins,
        maxs: near.maxs,
    }
}

/// The head is much narrower than the box: the line has to pass close to the
/// player's vertical axis.
const HEAD_RADIUS: f32 = 7.0;

fn passes_near_axis(start: Vec3, delta: Vec3, axis: Vec3, radius: f32) -> bool {
    let (dx, dy) = (delta[0], delta[1]);
    let (px, py) = (axis[0] - start[0], axis[1] - start[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 < 1e-6 {
        0.0
    } else {
        ((px * dx + py * dy) / len2).clamp(0.0, 1.0)
    };
    (px - dx * t).hypot(py - dy * t) <= radius
}

impl Server {
    pub(super) fn current_poses(&self) -> Vec<Option<Pose>> {
        self.clients
            .iter()
            .map(|c| {
                let c = c.as_ref().filter(|c| c.game.alive)?;
                let p = &c.player;
                Some(Pose {
                    origin: p.origin,
                    yaw: p.angles[1],
                    ducked: p.hull() == PlayerHull::Ducked,
                    mins: p.mins,
                    maxs: p.maxs,
                })
            })
            .collect()
    }

    pub(super) fn record_history(&mut self) {
        let now = Instant::now();
        let poses = self.current_poses();
        self.history.push_back((now, poses));
        while self
            .history
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > HISTORY)
        {
            self.history.pop_front();
        }
    }

    /// Other players as the shooter saw them: one round trip plus the
    /// client's interpolation delay ago. `cl_lc 0` turns this off.
    pub(super) fn poses_seen_by(&self, shooter: usize) -> Vec<Option<Pose>> {
        let mut poses = self.current_poses();
        let Some(c) = self.clients[shooter].as_ref() else {
            return poses;
        };
        if self.userinfo_value(shooter, "cl_lc").as_deref() == Some("0") {
            return poses;
        }
        let lerp = Duration::from_millis(c.lerp_msec.clamp(0, 100) as u64);
        let back = (c.ping() + lerp).min(MAX_UNLAG);
        let Some(target) = Instant::now().checked_sub(back) else {
            return poses;
        };
        let after = self.history.iter().position(|(t, _)| *t >= target);
        let (a, b, f) = match after {
            Some(0) | None => return poses,
            Some(i) => {
                let (ta, a) = &self.history[i - 1];
                let (tb, b) = &self.history[i];
                let span = tb.duration_since(*ta).as_secs_f32();
                let f = if span > 0.0 {
                    target.duration_since(*ta).as_secs_f32() / span
                } else {
                    1.0
                };
                (a, b, f)
            }
        };
        for (slot, pose) in poses.iter_mut().enumerate() {
            if slot == shooter || pose.is_none() {
                continue;
            }
            if let (Some(Some(pa)), Some(Some(pb))) = (a.get(slot), b.get(slot)) {
                *pose = Some(lerp_pose(pa, pb, f));
            }
        }
        poses
    }

    /// The first thing a line from `start` to `end` hits, skipping `skip` players.
    pub(super) fn trace_bullet(
        &self,
        poses: &[Option<Pose>],
        skip: &[usize],
        start: Vec3,
        end: Vec3,
    ) -> BulletHit {
        let physents = self.world.physents();
        let world = player_trace(
            &physents,
            &PlayerHulls::default(),
            PlayerHull::Point,
            start,
            end,
            PM_NORMAL,
            Ignore::None,
        );
        let delta = std::array::from_fn(|i| end[i] - start[i]);
        let mut best: Option<(f32, usize, HitGroup)> = None;
        for (slot, c) in self.clients.iter().enumerate() {
            let Some(c) = c.as_ref().filter(|c| c.game.alive && !skip.contains(&slot)) else {
                continue;
            };
            let Some(p) = poses.get(slot).copied().flatten() else {
                continue;
            };
            let mins = std::array::from_fn(|i| p.origin[i] + p.mins[i]);
            let maxs = std::array::from_fn(|i| p.origin[i] + p.maxs[i]);
            let Some(t) = segment_box(start, delta, mins, maxs) else {
                continue;
            };
            if t > world.fraction || best.is_some_and(|(bt, _, _)| bt <= t) {
                continue;
            }
            let ducked = p.ducked;
            let (t, group) = match self.hit_models.get(c.game.model) {
                Some(model) => {
                    let family = c
                        .weapons
                        .active
                        .and_then(crate::weapons::table::weapon)
                        .map_or("knife", |w| w.ext);
                    match model.trace(family, ducked, p.origin, p.yaw, start, end) {
                        Some((t, g)) => (t, HitGroup::from_model(g)),
                        None => continue,
                    }
                }
                None => {
                    let z = start[2] + delta[2] * t - p.origin[2];
                    let group = hitgroup_at(z, ducked);
                    if group == HitGroup::Head
                        && !passes_near_axis(start, delta, p.origin, HEAD_RADIUS)
                    {
                        continue;
                    }
                    (t, group)
                }
            };
            if t > world.fraction || best.is_some_and(|(bt, _, _)| bt <= t) {
                continue;
            }
            best = Some((t, slot, group));
        }
        if let Some((t, h, group)) = self.hostage_line_hit(start, delta)
            && t <= world.fraction
            && best.is_none_or(|(bt, _, _)| t < bt)
        {
            return BulletHit {
                end: std::array::from_fn(|i| start[i] + delta[i] * t),
                fraction: t,
                player: None,
                brush: None,
                hostage: Some((h, group)),
            };
        }
        match best {
            Some((t, slot, group)) => BulletHit {
                end: std::array::from_fn(|i| start[i] + delta[i] * t),
                fraction: t,
                player: Some((slot, group)),
                brush: None,
                hostage: None,
            },
            None => BulletHit {
                end: world.endpos,
                fraction: world.fraction,
                player: None,
                brush: world
                    .ent
                    .filter(|&e| e > 0 && world.fraction < 1.0)
                    .and_then(|e| self.world.physent_brushes().nth(e - 1)),
                hostage: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_enters_box() {
        let t = segment_box([-100.0, 0.0, 0.0], [200.0, 0.0, 0.0], [-16.0; 3], [16.0; 3]);
        assert!((t.unwrap() - 0.42).abs() < 1e-6);
        assert_eq!(
            segment_box(
                [-100.0, 50.0, 0.0],
                [200.0, 0.0, 0.0],
                [-16.0; 3],
                [16.0; 3]
            ),
            None
        );
        assert_eq!(
            segment_box([0.0; 3], [10.0, 0.0, 0.0], [-16.0; 3], [16.0; 3]),
            Some(0.0)
        );
    }

    #[test]
    fn poses_interpolate_across_the_yaw_seam() {
        let pose = |x: f32, yaw: f32| Pose {
            origin: [x, 0.0, 0.0],
            yaw,
            ducked: false,
            mins: [-16.0; 3],
            maxs: [16.0; 3],
        };
        let mid = lerp_pose(&pose(0.0, 350.0), &pose(10.0, 10.0), 0.5);
        assert!((mid.origin[0] - 5.0).abs() < 1e-5);
        assert!((mid.yaw - 360.0).abs() < 1e-3, "{}", mid.yaw);
    }

    #[test]
    fn hitgroups_by_height() {
        assert_eq!(hitgroup_at(25.0, false), HitGroup::Head);
        assert_eq!(hitgroup_at(10.0, false), HitGroup::Chest);
        assert_eq!(hitgroup_at(-20.0, false), HitGroup::LeftLeg);
        assert_eq!(hitgroup_at(10.0, true), HitGroup::Head);
    }

    #[test]
    fn head_needs_a_centred_line() {
        let axis = [0.0, 0.0, 0.0];
        assert!(passes_near_axis(
            [-100.0, 3.0, 0.0],
            [200.0, 0.0, 0.0],
            axis,
            7.0
        ));
        assert!(!passes_near_axis(
            [-100.0, 12.0, 0.0],
            [200.0, 0.0, 0.0],
            axis,
            7.0
        ));
    }
}
