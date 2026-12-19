//! How the carousel moves and where each card goes. Nothing here draws.

use crate::pixels::CARD_ASPECT;

/// Cards further than this from the centre are invisible.
pub const REACH: f64 = 5.0;
/// Cards loaded on each side, so that they are ready before they appear.
pub const READY: usize = 12;
/// Longer jumps skip the images in between, which nobody could see.
const LONGEST_TRAVEL: f64 = 14.0;
/// How fast the carousel follows the selection.
const STIFFNESS: f64 = 14.0;
/// Closer than this, in cards, it has arrived.
const CLOSE_ENOUGH: f64 = 0.002;

/// A position that follows the selected card, without overshooting it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    position: f64,
    velocity: f64,
    target: f64,
}

impl Motion {
    pub fn at(index: usize) -> Self {
        Self { position: index as f64, velocity: 0.0, target: index as f64 }
    }

    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn go_to(&mut self, index: usize) {
        self.target = index as f64;
        let distance = self.target - self.position;
        if distance.abs() > LONGEST_TRAVEL {
            self.position = self.target - LONGEST_TRAVEL * distance.signum();
        }
    }

    pub fn is_moving(&self) -> bool {
        self.position != self.target
    }

    /// The exact solution of a critically damped spring, so that the time
    /// between frames does not change the path.
    pub fn advance(&mut self, seconds: f64) {
        let distance = self.position - self.target;
        let pull = self.velocity + STIFFNESS * distance;
        let decay = (-STIFFNESS * seconds).exp();
        self.position = self.target + (distance + pull * seconds) * decay;
        self.velocity = (self.velocity - STIFFNESS * pull * seconds) * decay;
        if (self.position - self.target).abs() < CLOSE_ENOUGH && self.velocity.abs() < 0.1 {
            *self = Self { position: self.target, velocity: 0.0, target: self.target };
        }
    }
}

/// The place of a card. Lengths are relative to the width of the central one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// From the centre of the carousel to the centre of the card.
    pub x: f64,
    pub scale: f64,
    /// Around the vertical axis, in degrees.
    pub angle: f64,
    pub opacity: f64,
}

/// `offset` is the number of cards from the centre; negative on the left.
pub fn place(offset: f64) -> Place {
    let distance = offset.abs();
    // The first step turns the card; the following ones only move it.
    let turn = smooth(distance.min(1.0));
    let x = 0.80 * turn + 0.28 * (distance - 1.0).max(0.0);
    Place {
        x: x * offset.signum(),
        scale: 1.0 - 0.26 * turn,
        angle: -50.0 * turn * offset.signum(),
        opacity: 1.0 - smooth(((distance - 1.5) / (REACH - 1.5)).clamp(0.0, 1.0)),
    }
}

/// The cards to draw around a position, with the central one last, on top.
pub fn drawing_order(position: f64, count: usize) -> Vec<usize> {
    let first = (position - REACH).ceil().max(0.0) as usize;
    let end = ((position + REACH).floor() as usize + 1).min(count);
    let mut cards: Vec<_> = (first..end.max(first)).collect();
    let distance = |card: usize| (card as f64 - position).abs();
    cards.sort_by(|&a, &b| distance(b).total_cmp(&distance(a)));
    cards
}

/// The card under a point, measured from the centre of the carousel.
pub fn card_at((x, y): (f64, f64), position: f64, count: usize) -> Option<usize> {
    drawing_order(position, count).into_iter().rev().find(|&card| {
        let place = place(card as f64 - position);
        let half_width = place.scale * place.angle.to_radians().cos() / 2.0;
        let half_height = place.scale / CARD_ASPECT / 2.0;
        place.opacity > 0.05 && (x - place.x).abs() <= half_width && y.abs() <= half_height
    })
}

/// The cards to have ready around one, the closest first.
pub fn neighbours(centre: usize, count: usize) -> Vec<usize> {
    let mut cards: Vec<_> =
        (centre.saturating_sub(READY)..(centre + READY + 1).min(count)).collect();
    cards.sort_by_key(|card| card.abs_diff(centre));
    cards
}

fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_arrives_without_overshooting() {
        let mut motion = Motion::at(3);
        motion.go_to(5);
        let mut last = motion.position();
        let mut frames = 0;
        while motion.is_moving() {
            motion.advance(1.0 / 60.0);
            assert!(motion.position() >= last && motion.position() <= 5.0);
            last = motion.position();
            frames += 1;
        }
        assert_eq!(motion.position(), 5.0);
        assert!((10..60).contains(&frames), "{frames}");
    }

    #[test]
    fn the_frame_rate_does_not_change_the_path() {
        let (mut slow, mut fast) = (Motion::at(0), Motion::at(0));
        slow.go_to(4);
        fast.go_to(4);
        slow.advance(0.1);
        (0..10).for_each(|_| fast.advance(0.01));
        assert!((slow.position() - fast.position()).abs() < 1e-9);
    }

    #[test]
    fn long_jumps_are_shortened() {
        let mut motion = Motion::at(0);
        motion.go_to(1883);
        assert_eq!(motion.position(), 1883.0 - LONGEST_TRAVEL);
        motion.go_to(0);
        assert_eq!(motion.position(), LONGEST_TRAVEL);
    }

    #[test]
    fn the_centre_is_flat_and_the_ends_vanish() {
        let centre = Place { x: 0.0, scale: 1.0, angle: 0.0, opacity: 1.0 };
        assert_eq!(place(0.0), centre);
        assert_eq!(place(REACH).opacity, 0.0);
        let (left, right) = (place(-2.0), place(2.0));
        assert_eq!((left.x, left.angle), (-right.x, -right.angle));
        assert!(right.x > place(1.0).x && right.scale < 1.0);
    }

    #[test]
    fn only_the_cards_in_reach_are_drawn_and_the_central_one_is_last() {
        let cards = drawing_order(100.0, 1884);
        assert_eq!(cards.len(), 11);
        assert_eq!(cards.last(), Some(&100));
        assert_eq!(drawing_order(0.2, 1884).last(), Some(&0));
        assert_eq!(drawing_order(0.0, 2), [1, 0]);
        assert!(drawing_order(0.0, 0).is_empty());
    }

    #[test]
    fn the_closest_neighbours_go_first() {
        let cards = neighbours(50, 1884);
        assert_eq!(cards.len(), 2 * READY + 1);
        assert_eq!(cards[..3], [50, 49, 51]);
        assert_eq!(neighbours(0, 3), [0, 1, 2]);
        assert!(neighbours(0, 0).is_empty());
    }

    #[test]
    fn clicks_find_the_card_on_top() {
        assert_eq!(card_at((0.0, 0.0), 10.0, 1884), Some(10));
        assert_eq!(card_at((0.49, 0.0), 10.0, 1884), Some(10));
        for step in [1, 2, 3] {
            // The visible part of a card is the one away from the centre.
            let place = place(step as f64);
            let x = place.x + 0.9 * place.scale * place.angle.to_radians().cos() / 2.0;
            assert_eq!(card_at((x, 0.0), 10.0, 1884), Some(10 + step));
            assert_eq!(card_at((-x, 0.0), 10.0, 1884), Some(10 - step));
        }
        assert_eq!(card_at((0.0, 0.5), 10.0, 1884), None);
        assert_eq!(card_at((-0.9, 0.0), 0.0, 1884), None);
    }
}
