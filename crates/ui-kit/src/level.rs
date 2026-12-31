//! Levels in decibels, and where they sit on a fader or meter.
//!
//! Gains are linear (1.0 is 0 dB), like the engine uses. Faders and meters show them on
//! a console-style scale: 0 dB about ¾ of the way up, +6 dB at the top, and the space
//! below spread so the useful range (−30 dB and up) gets most of the travel.

/// The loudest a fader goes.
pub const MAX_DB: f32 = 6.0;

/// The quietest level with its own place on the scale. Below it, the last stretch of
/// the fader fades linearly to silence.
const FLOOR_DB: f32 = -60.0;

/// Points on the scale: (dB, position from 0 at the bottom to 1 at the top). Between them
/// the scale is linear in dB.
const SCALE: [(f32, f32); 8] = [
    (FLOOR_DB, 0.06),
    (-40.0, 0.18),
    (-30.0, 0.28),
    (-20.0, 0.40),
    (-10.0, 0.55),
    (-5.0, 0.65),
    (0.0, 0.75),
    (MAX_DB, 1.0),
];

/// The highest gain a fader reaches: +6 dB, almost 2×.
pub fn max_gain() -> f32 {
    db_to_gain(MAX_DB)
}

pub fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

/// Silence is −∞ dB.
pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.log10()
}

/// Where a gain sits on the scale, from 0 (silence) to 1 (+6 dB).
pub fn gain_to_position(gain: f32) -> f32 {
    let floor = db_to_gain(FLOOR_DB);
    if gain.is_nan() || gain <= floor {
        // Silence, or below the floor (NaN lands here too).
        return (gain.max(0.0) / floor * SCALE[0].1).clamp(0.0, SCALE[0].1);
    }
    let db = gain_to_db(gain).min(MAX_DB);
    for pair in SCALE.windows(2) {
        let [(db0, p0), (db1, p1)] = [pair[0], pair[1]];
        if db <= db1 {
            return p0 + (db - db0) / (db1 - db0) * (p1 - p0);
        }
    }
    1.0
}

/// The gain at a place on the scale: the reverse of [`gain_to_position`].
pub fn position_to_gain(position: f32) -> f32 {
    let position = position.clamp(0.0, 1.0);
    let (floor_db, floor_position) = SCALE[0];
    if position <= floor_position {
        return db_to_gain(floor_db) * position / floor_position;
    }
    for pair in SCALE.windows(2) {
        let [(db0, p0), (db1, p1)] = [pair[0], pair[1]];
        if position <= p1 {
            return db_to_gain(db0 + (position - p0) / (p1 - p0) * (db1 - db0));
        }
    }
    max_gain()
}

/// A gain as text, like "−3.2 dB" or "−∞ dB".
pub fn db_text(gain: f32) -> String {
    format!("{} dB", db_number(gain))
}

/// A gain in dB without the unit, short enough for under a meter: "-3.2", "+1.0", "-∞".
pub fn db_number(gain: f32) -> String {
    let db = gain_to_db(gain);
    if db < -99.9 || db.is_nan() {
        "-∞".to_string()
    } else if db.abs() < 0.05 {
        "0.0".to_string()
    } else {
        format!("{db:+.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_has_0_db_three_quarters_up_and_6_db_at_the_top() {
        assert!((gain_to_position(1.0) - 0.75).abs() < 1e-6);
        assert!((gain_to_position(max_gain()) - 1.0).abs() < 1e-6);
        assert_eq!(gain_to_position(0.0), 0.0);
        assert_eq!(gain_to_position(10.0), 1.0, "past the top stays at the top");
    }

    #[test]
    fn position_and_gain_convert_back_and_forth() {
        for i in 0..=100 {
            let position = i as f32 / 100.0;
            let back = gain_to_position(position_to_gain(position));
            assert!(
                (back - position).abs() < 1e-4,
                "{position} came back as {back}"
            );
        }
    }

    #[test]
    fn louder_is_always_higher() {
        let mut last = -1.0;
        for i in 0..=1000 {
            let position = gain_to_position(i as f32 / 500.0);
            assert!(position >= last);
            last = position;
        }
    }

    #[test]
    fn levels_read_as_short_db_text() {
        assert_eq!(db_text(1.0), "0.0 dB");
        assert_eq!(db_text(0.0), "-∞ dB");
        assert_eq!(db_number(0.5), "-6.0");
        assert_eq!(db_number(max_gain()), "+6.0");
    }
}
