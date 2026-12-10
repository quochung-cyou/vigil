//! What each resident does tonight [D]: a behaviour model, not physics.
//! Residents are vigil-day's roster (the same eight people as the website's
//! Day and Ward pages), so profile facts (walking aid, fall risk, gait speed)
//! agree across the site. Events overlap in time so the night staff have to
//! juggle calls.

use vigil_contract::AlarmThresholdsValue;
use vigil_day::residents::{roster, FallRisk, Profile};

/// The resident's alarm thresholds as the demo home commissioned them.
fn thresholds_of(profile: &Profile) -> AlarmThresholdsValue {
    let id = profile.id();
    vigil_world::demo_home::home().thresholds(&id).unwrap_or_else(|e| panic!("{e}")).clone()
}

#[derive(Clone, Debug, PartialEq)]
pub enum NightKind {
    /// Asleep all night (breathing measured by the room node's radar).
    SleepsThrough,
    /// Sits up in bed for a while, then lies back down.
    SitsUpInBed { sit_s: f32 },
    /// Sits on the bed edge, then lies back down without getting up.
    EdgeAndBack { edge_s: f32 },
    /// Gets up, walks to the bathroom and back; may fall on the way back
    /// after walking `fall_after_m`.
    Bathroom {
        stay_s: f32,
        fall_after_m: Option<f32>,
    },
    /// Goes to the bathroom and stays until staff come to check.
    LongBathroom,
    /// Leaves the apartment and walks to the lounge, then waits there.
    Wanders,
    /// Their seeded daily routine, 19:00 to 07:00 (crate::routine).
    Routine,
}

#[derive(Clone, Debug)]
pub struct NightPlan {
    pub profile: Profile,
    /// Seconds after the start when they wake (ignored for SleepsThrough).
    pub wake_s: f32,
    pub kind: NightKind,
    /// The resident's commissioned alarm thresholds (the demo home's file,
    /// vigil_world::demo_home): the bathroom check, the wander risk, the
    /// night-time bed exit that calls staff, the night window.
    pub thresholds: AlarmThresholdsValue,
    /// The walker starts out of reach (left by the armchair, vigil-world
    /// `Places::walker_start`) rather than where the resident leaves it at
    /// the bed (`WingResident::bed_place`).
    pub aid_out_of_reach: bool,
    /// The care plan's consent record: the robot's head camera may open to
    /// the responding carer in an emergency [D: care plan].
    pub emergency_video: bool,
    /// A scripted carer error on this resident's call [D: scripted carer
    /// action, stated in the story]; the room node's response to it is the
    /// product's own logic.
    pub carer_error: Option<CarerError>,
}

/// A carer's mistake the night's story scripts [D], to show what the room node does with it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum CarerError {
    /// At a fall, the carer taps Resolve this long after seeing the resident
    /// on the floor (at the fall itself when they are with the resident
    /// already, on arriving when they come after it), before the post-fall
    /// checks: the node refuses (NICE QS86 statements 4–6), the carer does
    /// the checks, helps the resident up and resolves with them.
    ResolvesBeforeChecks { after_fall_s: f32 },
}

/// The resident whose carer first tries to close the fall's call before the post-fall checks [D].
pub const CARER_ERROR_RESIDENT: u32 = 1;
/// How long after seeing the resident on the floor that carer taps Resolve, s [D].
pub const PREMATURE_RESOLVE_AFTER_S: f32 = 5.0;

/// What the night staff record after a fall in this wing [D]. The simulated
/// falls injure no one (the body model has no injuries), so the carers'
/// checks find no signs of fracture, spinal or head injury; they help the
/// resident up, which is what the simulated staff do; the GP is asked to
/// examine the resident on the morning round (QS86 statement 6).
pub fn carer_post_fall_checks() -> vigil_core::care::PostFallChecks {
    vigil_core::care::PostFallChecks {
        fracture_signs: false,
        spinal_injury_signs: false,
        moved: vigil_core::care::MoveMethod::StaffAssisted,
        medical_examination_by: "GP, on the morning round".into(),
        head_injury_suspected: false,
    }
}

impl NightPlan {
    /// The care plan's bathroom check, seconds.
    pub fn long_bathroom_s(&self) -> f32 {
        self.thresholds.long_bathroom_min * 60.0
    }

    /// The care plan's wander risk (leaving the apartment at night is an Alarm).
    pub fn wander_risk(&self) -> bool {
        self.thresholds.wander_risk
    }

    /// The resident's care plan through the product's mapping (the demo
    /// home's thresholds and policy, `CarePlanMsg::commissioned`) with
    /// `exit_zones` as the door rule's zones (none: no door rule): what the
    /// scoring reference replays the night with.
    pub fn care_plan(&self, exit_zones: Vec<Vec<[f32; 2]>>) -> vigil_nodes::msg::CarePlanMsg {
        let thresholds = AlarmThresholdsValue { apartment_door_alert: !exit_zones.is_empty(), ..self.thresholds.clone() };
        let dispatch = &vigil_world::demo_home::home().dispatch_policy;
        vigil_nodes::msg::CarePlanMsg::commissioned(&thresholds, dispatch, self.profile.uses_walking_aid, exit_zones)
            .unwrap_or_else(|e| panic!("{}: the care plan: {e}", self.profile.id()))
    }

    pub fn summary(&self) -> String {
        match &self.kind {
            NightKind::SleepsThrough => "Sleeps through".into(),
            NightKind::SitsUpInBed { .. } => "Sits up in bed, lies back down".into(),
            NightKind::EdgeAndBack { .. } => "Sits on the bed edge, lies back down".into(),
            NightKind::Bathroom {
                fall_after_m: Some(_),
                ..
            } => "Bathroom visit without the walking aid, out of reach; falls on the way back".into(),
            NightKind::Bathroom { .. } if self.aid_out_of_reach => {
                "Bathroom visit without the walking aid, out of reach".into()
            }
            NightKind::Bathroom { .. } => "Bathroom visit".into(),
            NightKind::LongBathroom => "Long bathroom stay; staff check".into(),
            NightKind::Wanders => "Leaves the room at night; staff walk them back".into(),
            NightKind::Routine => "Their routine night, 19:00 to 07:00".into(),
        }
    }

    /// A routine night for a resident of the roster (crate::routine).
    pub fn routine(profile: Profile) -> NightPlan {
        NightPlan {
            wake_s: 0.0,
            kind: NightKind::Routine,
            thresholds: thresholds_of(&profile),
            aid_out_of_reach: false,
            emergency_video: profile.number == EMERGENCY_VIDEO_RESIDENT,
            carer_error: None,
            profile,
        }
    }

    /// What happens in this resident's apartment tonight, as the apartment
    /// recording's description (the plan, not the outcome: the recording
    /// itself shows what the system did).
    pub fn story(&self, start_clock_s: f32) -> String {
        let wake = |s: f32| {
            let c = (start_clock_s + s).round() as u32 % 86_400;
            format!("{:02}:{:02}:{:02}", c / 3600, c / 60 % 60, c % 60)
        };
        let aid = if self.aid_out_of_reach {
            " The walking aid was left by the armchair, out of reach of the bed: the room node alerts the night staff without calling them. The resident waits for it, then gets up and walks without it, an alarm that calls a carer."
        } else {
            ""
        };
        match &self.kind {
            NightKind::SleepsThrough => "The resident sleeps through the night; the room node's radar measures their breathing.".into(),
            NightKind::SitsUpInBed { sit_s } => format!(
                "At {} the resident sits up in bed for {:.0} s and lies back down.",
                wake(self.wake_s),
                sit_s
            ),
            NightKind::EdgeAndBack { edge_s } => format!(
                "At {} the resident sits on the bed edge for {:.0} s and lies back down without getting up.",
                wake(self.wake_s),
                edge_s
            ),
            NightKind::Bathroom { stay_s, fall_after_m: Some(m) } => {
                let staff = match self.carer_error {
                    Some(CarerError::ResolvesBeforeChecks { after_fall_s }) => format!(
                        " The carer taps Resolve {after_fall_s:.0} s after seeing the resident on the floor, before the post-fall checks (a scripted carer action [D]); the room node refuses, since a fall is resolved with the post-fall checks (NICE QS86). The carer does the checks, helps the resident up and back to bed, and resolves the call with them."
                    ),
                    None => " The night staff do the post-fall checks (NICE QS86), help the resident up and back to bed, and resolve the call with them.".into(),
                };
                format!(
                    "At {} the resident wakes and sits on the bed edge.{aid} They walk to the bathroom, stay {:.0} s, and fall sideways {:.1} m into the walk back. The robot responds and checks breathing.{staff}",
                    wake(self.wake_s),
                    stay_s,
                    m
                )
            }
            NightKind::Bathroom { stay_s, fall_after_m: None } => format!(
                "At {} the resident wakes and sits on the bed edge.{aid} They walk to the bathroom, stay {:.0} s and walk back to bed.",
                wake(self.wake_s),
                stay_s
            ),
            NightKind::LongBathroom => format!(
                "At {} the resident gets up and goes to the bathroom, and stays. After {:.0} s the room node raises a long bathroom stay and the night staff come to check.",
                wake(self.wake_s),
                self.long_bathroom_s()
            ),
            NightKind::Wanders => format!(
                "At {} the resident gets up and leaves the apartment for the lounge; their care plan has a wander risk and calls staff to their bed exit at night, so the bed exit calls the night staff, who walk them back to bed.",
                wake(self.wake_s)
            ),
            NightKind::Routine => "The resident's routine night from 19:00 to 07:00 (the same seeded behaviour model as the day): the evening on the sofa, bedtime, falling asleep, awakenings and toilet trips, the morning wake-up.".into(),
        }
    }
}

/// The resident whose care plan records consent to emergency video from the
/// robot's head camera (docs/PLAN.md §1a #7); everyone else's carer gets the
/// depth silhouette only [D].
pub const EMERGENCY_VIDEO_RESIDENT: u32 = 1;

/// Tonight, for the eight residents of the roster.
pub fn tonight() -> Vec<NightPlan> {
    roster()
        .into_iter()
        .map(|p| {
            let (wake_s, kind, aid_out) = match p.number {
                1 => (
                    60.0,
                    NightKind::Bathroom {
                        stay_s: 40.0,
                        fall_after_m: Some(1.7),
                    },
                    true,
                ),
                3 => (
                    210.0,
                    NightKind::Bathroom {
                        stay_s: 90.0,
                        fall_after_m: None,
                    },
                    true,
                ),
                4 => (100.0, NightKind::LongBathroom, false),
                5 => (420.0, NightKind::EdgeAndBack { edge_s: 45.0 }, false),
                6 => (300.0, NightKind::Wanders, false),
                8 => (540.0, NightKind::SitsUpInBed { sit_s: 60.0 }, false),
                _ => (0.0, NightKind::SleepsThrough, false),
            };
            let falls = matches!(kind, NightKind::Bathroom { fall_after_m: Some(_), .. });
            NightPlan {
                thresholds: thresholds_of(&p),
                aid_out_of_reach: aid_out && p.uses_walking_aid,
                emergency_video: p.number == EMERGENCY_VIDEO_RESIDENT,
                carer_error: (falls && p.number == CARER_ERROR_RESIDENT)
                    .then_some(CarerError::ResolvesBeforeChecks { after_fall_s: PREMATURE_RESOLVE_AFTER_S }),
                wake_s,
                kind,
                profile: p,
            }
        })
        .collect()
}

pub fn risk_label(r: FallRisk) -> &'static str {
    r.label()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_residents_with_overlapping_events() {
        let plans = tonight();
        assert_eq!(plans.len(), 8);
        let active: Vec<&NightPlan> = plans
            .iter()
            .filter(|p| p.kind != NightKind::SleepsThrough)
            .collect();
        assert!(active.len() >= 5);
        let falls = plans
            .iter()
            .filter(|p| {
                matches!(
                    p.kind,
                    NightKind::Bathroom {
                        fall_after_m: Some(_),
                        ..
                    }
                )
            })
            .count();
        assert_eq!(falls, 1);
        // The one scripted carer error is on the fall's call, and the story says so.
        let scripted: Vec<&NightPlan> = plans.iter().filter(|p| p.carer_error.is_some()).collect();
        assert_eq!(scripted.len(), 1);
        assert!(matches!(scripted[0].kind, NightKind::Bathroom { fall_after_m: Some(_), .. }));
        assert!(scripted[0].story(0.0).contains("scripted carer action [D]"));
        assert!(carer_post_fall_checks().problems().is_empty(), "the carers' checks are complete");
        // A walker starts out of reach only for people who use one. The one
        // fall's does: story::expected's fall sequence is the walker-out-of-
        // reach night (B45: residents 1 and 3, by the armchair).
        for p in &plans {
            if p.aid_out_of_reach {
                assert!(p.profile.uses_walking_aid, "resident {}", p.profile.number);
            }
        }
        let out_of_reach: Vec<u32> = plans.iter().filter(|p| p.aid_out_of_reach).map(|p| p.profile.number).collect();
        assert_eq!(out_of_reach, [1, 3]);
        assert!(scripted[0].aid_out_of_reach, "the fall's resident's walker is out of reach");
        for p in plans.iter().filter(|p| p.aid_out_of_reach) {
            let (summary, story) = (p.summary(), p.story(0.0));
            assert!(summary.contains("without the walking aid") && story.contains("by the armchair"), "{summary} / {story}");
            assert!(!story.contains("robot brings") && !summary.contains("robot"), "{summary} / {story}");
        }
    }
}
