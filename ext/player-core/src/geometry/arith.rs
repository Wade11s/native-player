//! The arithmetic upstream `aspect_calc.py` relies on, reproduced exactly.
//!
//! Two things here are not the obvious Rust equivalents and must never be
//! "simplified":
//!
//! - Python's `round()` on a float rounds **half to even** (banker's
//!   rounding), while `f64::round` rounds half away from zero. A picture edge
//!   that lands on `n + 0.5` would move a whole pixel, so [`round_i64`] does it
//!   Python's way.
//! - Python's `//` on ints floors, while Rust's `/` truncates. The shift
//!   bounds and `_on_steps` are negative half the time, so [`floor_div`] is
//!   used wherever upstream writes `//`.
//!
//! [`Fraction`] is an exact rational with CPython's `limit_denominator`,
//! because `_shape_override` refuses to overflow VLC's 32-bit sums and its
//! output is a pair of whole numbers that must match to the digit.

/// What float error a shift worked out to lie on a whole pixel can carry
/// (upstream `_ROUNDING_SLACK`).
pub const ROUNDING_SLACK: f64 = 1e-6;

/// Python's `round(value)` for a float: the nearest whole number, ties to
/// even.
pub fn round_i64(value: f64) -> i64 {
    let floor = value.floor();
    let fraction = value - floor;

    let rounded = if fraction > 0.5 {
        floor + 1.0
    } else if fraction < 0.5 {
        floor
    } else if (floor as i64) % 2 == 0 {
        floor
    } else {
        floor + 1.0
    };

    rounded as i64
}

/// Python's `math.floor(value)`.
pub fn floor_i64(value: f64) -> i64 {
    value.floor() as i64
}

/// Python's `math.ceil(value)`.
pub fn ceil_i64(value: f64) -> i64 {
    value.ceil() as i64
}

/// Python's `math.floor(value + 0.5)`: the nearest whole number, ties up.
pub fn half_up_i64(value: f64) -> i64 {
    (value + 0.5).floor() as i64
}

/// Python's `a // b` for integers, `b` positive.
pub fn floor_div(a: i64, b: i64) -> i64 {
    debug_assert!(b > 0, "floor_div is only used with a positive divisor");
    a.div_euclid(b)
}

/// Python's `math.gcd(a, b)`: the greatest positive common divisor of the
/// magnitudes (0 for two zeros).
pub fn gcd(a: i128, b: i128) -> i128 {
    let mut a = a.abs();
    let mut b = b.abs();

    while b != 0 {
        let rest = a % b;
        a = b;
        b = rest;
    }

    a
}

/// An exact rational number, as upstream's `fractions.Fraction`: always
/// reduced, the denominator positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fraction {
    numerator: i128,
    denominator: i128,
}

impl Fraction {
    /// The rational `numerator / denominator`.
    ///
    /// # Panics
    ///
    /// If `denominator` is 0 — upstream raises `ZeroDivisionError` there, and
    /// [`super::placement::shape_override`] checks before it gets here.
    pub fn new(numerator: i128, denominator: i128) -> Self {
        assert!(denominator != 0, "a fraction needs a denominator");

        let sign = if denominator < 0 { -1 } else { 1 };
        let divisor = gcd(numerator, denominator);

        Self {
            numerator: sign * numerator / divisor,
            denominator: sign * denominator / divisor,
        }
    }

    /// A whole number as a fraction.
    pub fn from_integer(value: i128) -> Self {
        Self {
            numerator: value,
            denominator: 1,
        }
    }

    /// The reduced numerator (negative when the value is).
    pub fn numerator(&self) -> i128 {
        self.numerator
    }

    /// The reduced denominator (always positive).
    pub fn denominator(&self) -> i128 {
        self.denominator
    }

    /// Whether the value is 0, which is falsy in Python.
    pub fn is_zero(&self) -> bool {
        self.numerator == 0
    }

    /// `1 / self`.
    pub fn inverse(&self) -> Self {
        Self::new(self.denominator, self.numerator)
    }

    /// `self * other`.
    pub fn times(&self, other: &Self) -> Self {
        Self::new(
            self.numerator * other.numerator,
            self.denominator * other.denominator,
        )
    }

    /// CPython's `Fraction.limit_denominator`: the closest fraction whose
    /// denominator is at most `max_denominator`, found through the continued
    /// fraction of the value, the same candidate and the same tie-break.
    pub fn limit_denominator(&self, max_denominator: i128) -> Self {
        let max_denominator = max_denominator.max(1);

        if self.denominator <= max_denominator {
            return *self;
        }

        let (mut p0, mut q0, mut p1, mut q1) = (0_i128, 1_i128, 1_i128, 0_i128);
        let (mut n, mut d) = (self.numerator, self.denominator);

        loop {
            let whole = n.div_euclid(d);
            let q2 = q0 + whole * q1;

            if q2 > max_denominator {
                break;
            }

            let next_p = p0 + whole * p1;
            (p0, q0, p1, q1) = (p1, q1, next_p, q2);
            (n, d) = (d, n - whole * d);
        }

        let steps = (max_denominator - q0) / q1;

        // Which of (p0 + k*p1)/(q0 + k*q1) and p1/q1 is closer: the distance
        // between them is 1/(q1*(q0+k*q1)), the distance from p1/q1 to the
        // value is d/(q1*denominator), so compare 2*(q0+k*q1) with
        // denominator/d. On a tie CPython takes p1/q1, and with equal
        // denominators the lower bound.
        if 2 * d * (q0 + steps * q1) <= self.denominator {
            Self::new(p1, q1)
        } else {
            Self::new(p0 + steps * p1, q0 + steps * q1)
        }
    }
}

impl PartialOrd for Fraction {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Fraction {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.numerator * other.denominator).cmp(&(other.numerator * self.denominator))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_is_python_half_to_even() {
        assert_eq!(round_i64(0.5), 0);
        assert_eq!(round_i64(1.5), 2);
        assert_eq!(round_i64(2.5), 2);
        assert_eq!(round_i64(-0.5), 0);
        assert_eq!(round_i64(-1.5), -2);
        assert_eq!(round_i64(-2.5), -2);
        assert_eq!(round_i64(0.4999999999999999), 0);
        assert_eq!(round_i64(1694.5), 1694);
        assert_eq!(round_i64(1695.5), 1696);
    }

    #[test]
    fn half_up_rounds_ties_away() {
        assert_eq!(half_up_i64(0.5), 1);
        assert_eq!(half_up_i64(-0.5), 0);
        assert_eq!(half_up_i64(-1.5), -1);
    }

    #[test]
    fn floor_div_floors_like_python() {
        assert_eq!(floor_div(-100, 96), -2);
        assert_eq!(floor_div(100, 96), 1);
        assert_eq!(floor_div(-1, 96), -1);
    }

    #[test]
    fn fractions_reduce_and_normalise_sign() {
        assert_eq!(Fraction::new(6, -4), Fraction::new(-3, 2));
        assert_eq!(Fraction::new(0, -7), Fraction::from_integer(0));
        assert!(Fraction::from_integer(0).is_zero());
        assert_eq!(Fraction::new(-3, 2).inverse(), Fraction::new(-2, 3));
        assert_eq!(
            Fraction::new(2, 3).times(&Fraction::new(9, 4)),
            Fraction::new(3, 2)
        );
    }

    #[test]
    fn limit_denominator_matches_cpython() {
        // Values from CPython 3.12's own `fractions.Fraction`.
        assert_eq!(
            Fraction::new(1731, 3076).limit_denominator(1),
            Fraction::from_integer(1)
        );
        assert_eq!(
            Fraction::new(1731, 3076).limit_denominator(10),
            Fraction::new(5, 9)
        );
        assert_eq!(
            Fraction::new(1731, 3076).limit_denominator(100),
            Fraction::new(9, 16)
        );
        assert_eq!(
            Fraction::new(1731, 3076).limit_denominator(1000),
            Fraction::new(435, 773)
        );
        // A tie takes the lower bound, as CPython's comparison does.
        assert_eq!(
            Fraction::new(1, 2).limit_denominator(1),
            Fraction::from_integer(0)
        );
        assert_eq!(
            Fraction::new(3, 2).limit_denominator(1),
            Fraction::from_integer(1)
        );
        // Already within the limit: unchanged.
        assert_eq!(
            Fraction::new(3, 2).limit_denominator(2),
            Fraction::new(3, 2)
        );
    }
}
