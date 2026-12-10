//! The residents of the Rosewood wing: one per room, fixed traits [D].
//!
//! Traits are a design reference for the demo ward, not real people. Daily
//! timings vary per resident through the seeded behaviour model (schedule).

use vigil_contract::ResidentInfo;

/// Fall-risk category as care staff record it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallRisk {
    Low,
    Medium,
    High,
}

impl FallRisk {
    pub fn label(self) -> &'static str {
        match self {
            FallRisk::Low => "Low",
            FallRisk::Medium => "Medium",
            FallRisk::High => "High",
        }
    }
}

/// Where a walker user leaves the walker when they sit down on the bed [D].
/// Both are what guidance allows: the frame is let go once the bed is
/// against the back of the legs, and kept within reach; no guidance names a
/// place, and staff disagree on keeping it near the bed (docs/RESIDENTS.md
/// lists the sources). No source gives how often each happens, so the
/// roster gives each to two of the four walker users, apt-1 one and apt-3
/// the other, so that the scripted night shows both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum AidParking {
    /// Let go where they sat down: in front of them at the bed edge.
    InFront,
    /// Let go in front, then, still seated, pushed aside to the care plan's
    /// place beside the bed (`Places::aid_bedside`).
    Bedside,
}

/// What a resident does with the en-suite bathroom door while they are in
/// the bathroom [D: an assumption from guidance, not an observed rate]:
/// guidance asks for the toilet door to be left open for people with
/// dementia and for privacy when they use the toilet, and residents in
/// independent living were seen to leave it ajar or shut (docs/RESIDENTS.md
/// "The bathroom door" quotes the sources). The roster gives the walker
/// users (1, 3, 5, 7) an open door, residents 4 and 8 an ajar one and 2 and
/// 6 a closed one. Whatever the habit, they open it fully to come out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BathDoorHabit {
    /// Left open square to the wall.
    Open,
    /// Pulled to, ajar (`AJAR_RAD`).
    Ajar,
    /// Closed.
    Closed,
}

impl BathDoorHabit {
    /// An ajar door's opening angle, radians [D].
    pub const AJAR_RAD: f32 = core::f32::consts::FRAC_PI_6;

    /// The angle they set the door to once inside (vigil_contract::DoorFrame).
    pub fn open_rad(self) -> f32 {
        match self {
            BathDoorHabit::Open => vigil_contract::door::DOOR_OPEN_RAD,
            BathDoorHabit::Ajar => Self::AJAR_RAD,
            BathDoorHabit::Closed => vigil_contract::door::DOOR_CLOSED_RAD,
        }
    }
}

/// One resident of the ward.
#[derive(Clone, Debug)]
pub struct Profile {
    /// 1-based resident and room number.
    pub number: u32,
    /// Uses a walker for every walk.
    pub uses_walking_aid: bool,
    pub fall_risk: FallRisk,
    /// Comfortable walking speed, m/s [D: 0.3-0.6 m/s, frail-elderly gait].
    /// The walker users' 0.30-0.45 m/s lie within what rollator users walk
    /// (Costamagna 2019, PLoS One, PMC6353162: 0.27-0.76 m/s) and care-home
    /// usual pace (Kuys 2014, JAMDA, PubMed 24388775: 0.475 m/s, 95 % CI
    /// 0.396-0.554). With a walker it is their speed with it (vigil-world `gait`).
    pub walk_speed_m_s: f32,
    /// Family visits in person this afternoon.
    pub family_visit: bool,
    /// Spends daytime chair time in the bedroom armchair rather than on the
    /// sofa (meals and evening TV stay in the living room).
    pub armchair_by_day: bool,
    /// Where they leave the walker at the bed (walker users only) [D].
    pub aid_parking: Option<AidParking>,
    /// What they do with the bathroom door while inside [D].
    pub bath_door: BathDoorHabit,
}

impl Profile {
    pub fn id(&self) -> String {
        format!("resident-{}", self.number)
    }

    pub fn room_id(&self) -> String {
        format!("room-{}", self.number)
    }

    /// How they walk (vigil-world `gait`): at their speed, turning at the
    /// rate for their fall risk (high: the fallers' rate).
    pub fn rates(&self) -> vigil_world::gait::Rates {
        vigil_world::gait::Rates::new(self.walk_speed_m_s, self.fall_risk == FallRisk::High)
    }

    /// The ceiling node in this resident's room (event and radar source).
    pub fn node_id(&self) -> String {
        format!("ceiling-node-{}", self.number)
    }

    pub fn info(&self) -> ResidentInfo {
        ResidentInfo {
            id: self.id(),
            display_name: format!("Resident, room {}", self.number),
            room: self.room_id(),
            uses_walking_aid: self.uses_walking_aid,
            fall_risk: self.fall_risk.label().into(),
        }
    }
}

/// The eight residents [D]. Resident 1 is the night episode's resident
/// (walker, high fall risk) and walks at the episode's scripted speed. With a
/// high fall risk, resident 1 keeps daytime walks short and sits in the
/// bedroom armchair, next to the robot's dock (the robot cannot get through
/// to the living room on the current layout; see `places`).
pub fn roster() -> Vec<Profile> {
    use AidParking::*;
    use BathDoorHabit::{Ajar, Closed, Open};
    use FallRisk::*;
    let episode_speed = vigil_world::resident::script::Script::default().walk_speed_m_s;
    // (walker parking or None without a walker, risk, speed m/s, family visit, armchair by day, bathroom door)
    let table = [
        (Some(InFront), High, episode_speed, false, true, Open),
        (None, Low, 0.60, true, false, Closed),
        (Some(Bedside), Medium, 0.40, false, false, Open),
        (None, Medium, 0.50, false, false, Ajar),
        (Some(InFront), High, 0.30, true, false, Open),
        (None, Low, 0.55, false, false, Closed),
        (Some(Bedside), Medium, 0.45, true, false, Open),
        (None, Low, 0.50, false, false, Ajar),
    ];
    table
        .into_iter()
        .enumerate()
        .map(|(i, (parking, risk, speed, family, armchair, door))| Profile {
            number: i as u32 + 1,
            uses_walking_aid: parking.is_some(),
            fall_risk: risk,
            walk_speed_m_s: speed,
            family_visit: family,
            armchair_by_day: armchair,
            aid_parking: parking,
            bath_door: door,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resident_one_matches_the_night_episode() {
        let r = &roster()[0];
        let info = r.info();
        assert_eq!(info.id, "resident-1");
        assert_eq!(info.display_name, "Resident, room 1");
        assert!(info.uses_walking_aid);
        assert_eq!(info.fall_risk, "High");
    }

    #[test]
    fn roster_is_eight_residents_with_plausible_speeds() {
        let r = roster();
        assert_eq!(r.len(), 8);
        assert!(r.iter().all(|p| (0.3..=0.6).contains(&p.walk_speed_m_s)));
        let family = r.iter().filter(|p| p.family_visit).count();
        assert!((2..=3).contains(&family));
    }

    #[test]
    fn walker_users_have_a_parking_habit_and_the_scripted_night_shows_both() {
        let r = roster();
        assert!(r.iter().all(|p| p.uses_walking_aid == p.aid_parking.is_some()));
        // Apartments 1 and 3 are the scripted night's walker users.
        assert_eq!((r[0].aid_parking, r[2].aid_parking), (Some(AidParking::InFront), Some(AidParking::Bedside)));
        let in_front = r.iter().filter(|p| p.aid_parking == Some(AidParking::InFront)).count();
        assert_eq!(in_front, 2, "two of the four walker users each way");
    }

    /// The bathroom door habits [D]: the walker users leave it open, 4 and 8
    /// pull it ajar, 2 and 6 close it.
    #[test]
    fn walker_users_leave_the_bathroom_door_open_and_the_others_ajar_or_closed() {
        use BathDoorHabit::*;
        let habits: Vec<BathDoorHabit> = roster().iter().map(|p| p.bath_door).collect();
        assert_eq!(habits, [Open, Closed, Open, Ajar, Open, Closed, Open, Ajar]);
        assert!(roster().iter().all(|p| p.uses_walking_aid == (p.bath_door == Open)));
        assert_eq!(Open.open_rad(), core::f32::consts::FRAC_PI_2);
        assert_eq!(Closed.open_rad(), 0.0);
        assert!((Ajar.open_rad() - 30f32.to_radians()).abs() < 1e-6);
    }
}
