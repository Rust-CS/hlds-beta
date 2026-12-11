//! Counter-Strike game state shared by the rules and plugins.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Team {
    #[default]
    Unassigned,
    Terrorist,
    CounterTerrorist,
    Spectator,
}

impl Team {
    /// The name the client's scoreboard expects in `TeamInfo`.
    pub fn wire_name(self) -> &'static str {
        match self {
            Team::Unassigned => "UNASSIGNED",
            Team::Terrorist => "TERRORIST",
            Team::CounterTerrorist => "CT",
            Team::Spectator => "SPECTATOR",
        }
    }

    /// Team number in `ScoreInfo`.
    pub fn score_id(self) -> i16 {
        match self {
            Team::Unassigned => 0,
            Team::Terrorist => 1,
            Team::CounterTerrorist => 2,
            Team::Spectator => 3,
        }
    }

    pub fn other(self) -> Team {
        match self {
            Team::Terrorist => Team::CounterTerrorist,
            Team::CounterTerrorist => Team::Terrorist,
            t => t,
        }
    }

    pub fn is_playing(self) -> bool {
        matches!(self, Team::Terrorist | Team::CounterTerrorist)
    }
}

/// The text menu a player has open, so `menuselect N` can be interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Menu {
    #[default]
    None,
    Team,
    Class(Team),
    Buy(BuyMenu),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuyMenu {
    Main,
    Pistol,
    Shotgun,
    Smg,
    Rifle,
    MachineGun,
    Equipment,
}

/// Per-player game state that outlives a single life.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerGame {
    pub team: Team,
    /// Player model, chosen in the class menu.
    pub model: &'static str,
    pub alive: bool,
    pub frags: i32,
    pub deaths: i32,
    pub money: i32,
    pub armor: i32,
    pub helmet: bool,
    pub in_buy_zone: bool,
    pub in_bomb_zone: bool,
    pub in_rescue_zone: bool,
    /// Hostages killed as a T; too many gets the player kicked.
    pub hostages_killed: u32,
    pub defuser: bool,
    pub defusing: bool,
    pub menu: Menu,
    /// Joined after the round started; spawns at the next one.
    pub waiting: bool,
}

pub const T_MODELS: [&str; 4] = ["terror", "leet", "arctic", "guerilla"];
pub const CT_MODELS: [&str; 4] = ["urban", "gsg9", "sas", "gign"];

/// Model for a class menu choice (1-4); anything else picks one at random.
pub fn class_model(team: Team, choice: u32, random: usize) -> &'static str {
    let models = if team == Team::Terrorist {
        &T_MODELS
    } else {
        &CT_MODELS
    };
    match choice {
        1..=4 => models[choice as usize - 1],
        _ => models[random % models.len()],
    }
}
