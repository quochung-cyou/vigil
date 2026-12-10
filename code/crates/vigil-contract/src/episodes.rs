//! Alarm episodes as the room node recorded them (vigil_care::episode, the
//! one lifecycle): opened by a raising alert, acknowledged, arrived and
//! resolved from the staff app, escalated or auto-resolved by the rules,
//! with the robot's responses, the staff commands it applied or refused,
//! and a fall's post-fall checks. Readers show it; they never derive it again.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vigil_core::care::{EventKind, Severity};
use vigil_core::time::MonoS;

/// The post-fall checks (NICE QS86 statements 4–6) with their one rule,
/// `PostFallChecks::problems`, the staff app's actions and an episode's key
/// on its room node: shared with the room node's rules (vigil-core), so the
/// cloud and the node agree on them and their encoding.
pub use vigil_core::care::{EpisodeKey, MoveMethod, PostFallChecks, StaffActionKind};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EpisodeRaise {
    pub t: MonoS,
    pub kind: EventKind,
    pub severity: Severity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum EpisodeResolution {
    /// A carer resolved it in the staff app.
    Staff,
    /// Alerts only, and the room node confirmed the resident back in bed.
    Auto,
}

/// The robot's response to an episode (dispatched, arrived, brought the
/// aid, checked breathing or depth, opened or closed its camera): recorded
/// on it, never raising, never the headline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EpisodeResponse {
    pub t: MonoS,
    pub kind: EventKind,
    /// Who reported it (the robot).
    pub source: String,
}

/// A staff command the room node refused, with the reason the staff app
/// shows as it is (for a fall: the unmet QS86 statements).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RefusedAction {
    pub t: MonoS,
    pub action: StaffActionKind,
    /// The carer (staff pseudonym).
    pub by: Option<String>,
    pub command_id: Option<String>,
    pub reason: String,
}

/// One alarm episode. Its key, for good, is (`source`, `boot`, `bootNonce`,
/// `id`): the room node, its boot (one start of its care rules from
/// power-on state: a persisted counter, for order, and a random nonce, for
/// uniqueness) and the episode's id in that boot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AlarmEpisode {
    /// Per apartment and boot, in opening order.
    pub id: u32,
    /// The room node's boot counter when it opened.
    pub boot: u32,
    /// That boot's random nonce, as 16 hex digits.
    #[serde(with = "vigil_core::hex_u64")]
    #[ts(type = "string")]
    pub boot_nonce: u64,
    pub apartment_id: String,
    pub resident_id: String,
    /// The room node that raised it.
    pub source: String,
    pub opened_t: MonoS,
    /// Every raising alert, in order.
    pub raised: Vec<EpisodeRaise>,
    /// The headline at every change (highest severity; among equal, the
    /// latest until acknowledged; after that only a higher severity).
    pub headlines: Vec<EpisodeRaise>,
    pub acknowledged_t: Option<MonoS>,
    /// Who acknowledged it (staff pseudonym).
    pub acknowledged_by: Option<String>,
    pub arrived_t: Option<MonoS>,
    pub arrived_by: Option<String>,
    pub escalated_t: Option<MonoS>,
    pub resolved_t: Option<MonoS>,
    pub resolved_by: Option<String>,
    pub resolution: Option<EpisodeResolution>,
    /// The robot's responses, in order.
    pub responses: Vec<EpisodeResponse>,
    /// Staff commands the node refused, in order (the episode stayed open).
    pub refused: Vec<RefusedAction>,
    /// For a fall: the post-fall checks it was resolved with.
    pub post_fall: Option<PostFallChecks>,
    /// The id of every staff command the node applied, in order.
    pub applied_commands: Vec<String>,
}

/// What the room node did with a staff command: its reply, which the
/// gateway relays to the cloud as the command's result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum CommandOutcome {
    Applied,
    /// Refused, with the reason (recorded on the episode; the staff app shows it as it is).
    Rejected { reason: String },
    /// The command names an episode that is not one of the node's current boot.
    Stale { reason: String },
}

/// One of the room node's episode records, uplinked after the change that
/// made it: the whole record, at the node time it changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EpisodeUpdate {
    pub t: MonoS,
    pub episode: AlarmEpisode,
}

impl EpisodeUpdate {
    /// The records as they stand after the updates, in order: the last
    /// record per episode key, in the order the episodes first appear.
    pub fn replay(updates: &[EpisodeUpdate]) -> Vec<AlarmEpisode> {
        let key = |e: &AlarmEpisode| (e.source.clone(), e.boot, e.boot_nonce, e.id);
        let mut out: Vec<AlarmEpisode> = Vec::new();
        for u in updates {
            match out.iter_mut().find(|e| key(e) == key(&u.episode)) {
                Some(e) => *e = u.episode.clone(),
                None => out.push(u.episode.clone()),
            }
        }
        out
    }
}

impl AlarmEpisode {
    /// Two runs' episodes, by everything but the room node's boot (its
    /// counter, how often that node's care rules have started, and its
    /// random nonce: the node's, not the episode's). What two buses' runs
    /// of the same night compare.
    pub fn same_lifecycles(a: &[AlarmEpisode], b: &[AlarmEpisode]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(x, y)| *x == AlarmEpisode { boot: x.boot, boot_nonce: x.boot_nonce, ..y.clone() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(id: u32, resolved_t: Option<MonoS>) -> AlarmEpisode {
        let raise = EpisodeRaise { t: MonoS::new(1.0), kind: EventKind::Fall, severity: Severity::Alarm };
        AlarmEpisode {
            id,
            boot: 2,
            boot_nonce: u64::MAX - 7,
            apartment_id: "apt-1".into(),
            resident_id: "resident-1".into(),
            source: "ceiling-node-1".into(),
            opened_t: MonoS::new(1.0),
            raised: vec![raise],
            headlines: vec![raise],
            acknowledged_t: None,
            acknowledged_by: None,
            arrived_t: None,
            arrived_by: None,
            escalated_t: None,
            resolved_t,
            resolved_by: None,
            resolution: resolved_t.map(|_| EpisodeResolution::Staff),
            responses: Vec::new(),
            refused: Vec::new(),
            post_fall: None,
            applied_commands: Vec::new(),
        }
    }

    #[test]
    fn updates_replay_to_the_last_record_of_each_episode_in_first_seen_order() {
        let u = |t: f64, e: AlarmEpisode| EpisodeUpdate { t: MonoS::new(t), episode: e };
        let updates = [u(1.0, episode(1, None)), u(2.0, episode(2, None)), u(3.0, episode(1, Some(MonoS::new(3.0))))];
        assert_eq!(EpisodeUpdate::replay(&updates), vec![episode(1, Some(MonoS::new(3.0))), episode(2, None)]);
        // The same id in another boot is another episode.
        let other = AlarmEpisode { boot: 3, ..episode(1, None) };
        assert_eq!(EpisodeUpdate::replay(&[updates[2].clone(), u(4.0, other.clone())]).len(), 2);
    }

    #[test]
    fn the_nonce_and_the_outcome_keep_their_wire_shape() {
        let json = serde_json::to_value(episode(1, None)).unwrap();
        assert_eq!(json["bootNonce"], "fffffffffffffff8");
        assert_eq!(serde_json::from_value::<AlarmEpisode>(json).unwrap(), episode(1, None));
        let r = CommandOutcome::Rejected { reason: "x".into() };
        assert_eq!(serde_json::to_string(&r).unwrap(), r#"{"Rejected":{"reason":"x"}}"#);
        assert_eq!(serde_json::to_string(&CommandOutcome::Applied).unwrap(), r#""Applied""#);
    }
}
