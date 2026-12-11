use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::{Api, Chat, Plugin, settings};

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// Share of players that must type `rtv` to start a vote.
    rtv_ratio: f32,
    /// Seconds after map start before `rtv` is accepted.
    rtv_delay: u64,
    /// Maps offered in a vote (taken from `maps.cycle`).
    choices: usize,
    vote_seconds: u64,
    /// Start a vote this many seconds before the time limit runs out; 0 = never.
    vote_before_end: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            rtv_ratio: 0.6,
            rtv_delay: 60,
            choices: 5,
            vote_seconds: 20,
            vote_before_end: 180,
        }
    }
}

enum State {
    Idle,
    Voting {
        options: Vec<String>,
        votes: HashMap<usize, usize>,
        ends: Instant,
    },
    Changing {
        map: String,
        at: Instant,
    },
    /// Next map is chosen; wait for the map to end on its own.
    Decided,
}

pub struct MapVote {
    s: Settings,
    loaded: Instant,
    map: String,
    rockers: HashSet<usize>,
    state: State,
}

impl MapVote {
    pub fn new(table: &toml::Table) -> Result<Self, String> {
        Ok(Self {
            s: settings(table)?,
            loaded: Instant::now(),
            map: String::new(),
            rockers: HashSet::new(),
            state: State::Idle,
        })
    }

    fn reset_for(&mut self, map: String) {
        self.map = map;
        self.loaded = Instant::now();
        self.rockers.clear();
        self.state = State::Idle;
    }

    fn start_vote(&mut self, api: &mut Api) {
        let current = api.current_map();
        let mut options: Vec<String> = Vec::new();
        let next = api.next_map();
        let cycle = api.map_cycle();
        let start = cycle.iter().position(|m| *m == next).unwrap_or(0);
        for i in 0..cycle.len() {
            let m = &cycle[(start + i) % cycle.len()];
            if !m.eq_ignore_ascii_case(&current) && !options.contains(m) && api.map_exists(m) {
                options.push(m.clone());
            }
            if options.len() == self.s.choices {
                break;
            }
        }
        if options.is_empty() {
            api.say_all("No other maps to vote for.");
            return;
        }
        options.push(format!("{current} (extend)"));
        api.say_all("Vote for the next map — type its number in chat:");
        for (i, m) in options.iter().enumerate() {
            api.say_all(&format!("  {}. {m}", i + 1));
        }
        self.state = State::Voting {
            options,
            votes: HashMap::new(),
            ends: Instant::now() + Duration::from_secs(self.s.vote_seconds),
        };
    }

    fn finish_vote(&mut self, api: &mut Api, rocked: bool) {
        let State::Voting { options, votes, .. } = &self.state else {
            return;
        };
        let mut tally = vec![0usize; options.len()];
        for &choice in votes.values() {
            tally[choice] += 1;
        }
        let best = (0..options.len())
            .max_by_key(|&i| (tally[i], std::cmp::Reverse(i)))
            .unwrap_or(0);
        let extend = best == options.len() - 1;
        if extend {
            api.say_all(&format!(
                "Vote over: staying on this map ({} votes).",
                tally[best]
            ));
            self.rockers.clear();
            self.state = State::Idle;
            self.loaded = Instant::now();
            return;
        }
        let map = options[best].clone();
        if rocked {
            api.say_all(&format!(
                "Vote over: {map} won with {} votes. Changing in 5 seconds.",
                tally[best]
            ));
            self.state = State::Changing {
                map,
                at: Instant::now() + Duration::from_secs(5),
            };
        } else {
            api.say_all(&format!("Vote over: next map is {map}."));
            let _ = api.console(&format!("set maps.next {map}"));
            self.state = State::Decided;
        }
    }

    fn rock(&mut self, api: &mut Api, slot: usize) {
        if !matches!(self.state, State::Idle) {
            api.say_to(slot, "A vote is already running or decided.");
            return;
        }
        let wait = Duration::from_secs(self.s.rtv_delay).saturating_sub(self.loaded.elapsed());
        if !wait.is_zero() {
            api.say_to(
                slot,
                &format!("Rock the vote is allowed in {} s.", wait.as_secs() + 1),
            );
            return;
        }
        self.rockers.insert(slot);
        let players = api.players().iter().filter(|p| !p.bot).count().max(1);
        let needed = ((players as f32 * self.s.rtv_ratio).ceil() as usize).max(1);
        let name = api.player(slot).map(|p| p.name).unwrap_or_default();
        if self.rockers.len() >= needed {
            api.say_all(&format!("{name} rocked the vote. Starting map vote!"));
            self.start_vote(api);
        } else {
            api.say_all(&format!(
                "{name} wants to change the map ({}/{needed}). Type rtv to agree.",
                self.rockers.len()
            ));
        }
    }
}

impl Plugin for MapVote {
    fn name(&self) -> &str {
        "mapvote"
    }

    fn player_left(&mut self, _api: &mut Api, slot: usize, _name: &str) {
        self.rockers.remove(&slot);
        if let State::Voting { votes, .. } = &mut self.state {
            votes.remove(&slot);
        }
    }

    fn chat(&mut self, api: &mut Api, slot: usize, text: &str, _team_only: bool) -> Chat {
        let text = text.trim().to_ascii_lowercase();
        if let State::Voting { options, votes, .. } = &mut self.state
            && let Ok(n) = text.parse::<usize>()
            && (1..=options.len()).contains(&n)
        {
            votes.insert(slot, n - 1);
            let choice = options[n - 1].clone();
            api.say_to(slot, &format!("You voted for {choice}."));
            return Chat::Block;
        }
        match text.as_str() {
            "rtv" | "rockthevote" => self.rock(api, slot),
            "nextmap" => {
                let next = api.next_map();
                api.say_all(&format!("Next map: {next}"));
            }
            "currentmap" => {
                let map = api.current_map();
                api.say_all(&format!("Current map: {map}"));
            }
            "timeleft" => match api.time_left() {
                Some(t) => {
                    let s = t.as_secs();
                    api.say_all(&format!("Time left: {}:{:02}", s / 60, s % 60));
                }
                None => api.say_all("No time limit on this map."),
            },
            _ => return Chat::Pass,
        }
        Chat::Pass
    }

    fn tick(&mut self, api: &mut Api) {
        let map = api.current_map();
        if map != self.map {
            self.reset_for(map);
        }
        match &self.state {
            State::Idle => {
                if self.s.vote_before_end > 0
                    && api
                        .time_left()
                        .is_some_and(|t| t.as_secs() <= self.s.vote_before_end)
                {
                    self.start_vote(api);
                    if let State::Voting { .. } = self.state {
                        self.rockers.clear();
                    }
                    self.rockers.insert(usize::MAX);
                }
            }
            State::Voting { ends, .. } if Instant::now() >= *ends => {
                let rocked = !self.rockers.contains(&usize::MAX);
                self.finish_vote(api, rocked);
            }
            State::Changing { map, at } if Instant::now() >= *at => {
                let map = map.clone();
                if let Err(e) = api.change_map(&map) {
                    api.say_all(&format!("Cannot change map: {e}"));
                    self.state = State::Idle;
                }
            }
            _ => {}
        }
    }
}
