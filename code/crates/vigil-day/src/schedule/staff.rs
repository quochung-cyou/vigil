//! Who is on duty: care staff shifts for the wing [D].
//!
//! Three shifts as in most care homes: day 07:00-15:00 and evening
//! 15:00-23:00 with two carers (rooms 1-4 and 5-8), night 23:00-07:00 with
//! one carer for the whole wing. "staff-1" is the night carer, the same id
//! the night episode uses for the carer who answers the fall alarm.

use crate::timeline::hm;

/// Day shift start, seconds after midnight [D].
pub const DAY_SHIFT_S: u32 = hm(7, 0);
/// Evening shift start [D].
pub const EVENING_SHIFT_S: u32 = hm(15, 0);
/// Night shift start [D].
pub const NIGHT_SHIFT_S: u32 = hm(23, 0);
/// Rooms per day/evening carer [D].
const ROOMS_PER_CARER: u32 = 4;

/// Staff id of the carer looking after `room` (1-based) at `t_s`.
pub fn on_duty(room: u32, t_s: u32) -> String {
    let group = (room.saturating_sub(1) / ROOMS_PER_CARER).min(1);
    let id = if !(DAY_SHIFT_S..NIGHT_SHIFT_S).contains(&t_s) {
        1
    } else if t_s < EVENING_SHIFT_S {
        2 + group
    } else {
        4 + group
    };
    format!("staff-{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts() {
        assert_eq!(on_duty(1, hm(2, 12)), "staff-1");
        assert_eq!(on_duty(8, hm(23, 30)), "staff-1");
        assert_eq!(on_duty(3, hm(8, 0)), "staff-2");
        assert_eq!(on_duty(6, hm(8, 0)), "staff-3");
        assert_eq!(on_duty(4, hm(20, 0)), "staff-4");
        assert_eq!(on_duty(5, hm(20, 0)), "staff-5");
    }
}
