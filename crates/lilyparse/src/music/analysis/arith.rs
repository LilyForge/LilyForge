// SPDX-License-Identifier: MIT OR Apache-2.0

//! Checked rational arithmetic.
//!
//! `num_rational`'s operators panic on `i64` overflow in debug builds and wrap in release ones.
//! Neither is acceptable for text a user is typing: a tuplet nested inside a tuplet inside a long
//! piece can push a moment's denominator past `i64`. Every sum and product this module's callers
//! make goes through here and becomes `None` — an unknown length — instead.

use crate::music::Rational;

/// `a + b`, or `None` if the reduced result does not fit.
#[must_use]
pub fn checked_add(a: Rational, b: Rational) -> Option<Rational> {
    let numer = i128::from(*a.numer()) * i128::from(*b.denom())
        + i128::from(*b.numer()) * i128::from(*a.denom());
    let denom = i128::from(*a.denom()) * i128::from(*b.denom());
    reduce(numer, denom)
}

/// `a * b`, or `None` if the reduced result does not fit.
#[must_use]
pub fn checked_mul(a: Rational, b: Rational) -> Option<Rational> {
    let numer = i128::from(*a.numer()) * i128::from(*b.numer());
    let denom = i128::from(*a.denom()) * i128::from(*b.denom());
    reduce(numer, denom)
}

fn reduce(numer: i128, denom: i128) -> Option<Rational> {
    if denom == 0 {
        return None;
    }
    let divisor = gcd(numer.unsigned_abs(), denom.unsigned_abs()).max(1);
    let divisor = i128::try_from(divisor).ok()?;
    let (mut numer, mut denom) = (numer / divisor, denom / divisor);
    if denom < 0 {
        numer = -numer;
        denom = -denom;
    }
    Some(Rational::new_raw(
        i64::try_from(numer).ok()?,
        i64::try_from(denom).ok()?,
    ))
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn sums_and_products_reduce() {
        assert_eq!(
            checked_add(Rational::new(1, 4), Rational::new(1, 12)),
            Some(Rational::new(1, 3))
        );
        assert_eq!(
            checked_mul(Rational::new(2, 3), Rational::new(3, 8)),
            Some(Rational::new(1, 4))
        );
        assert_eq!(
            checked_add(Rational::new(-1, 2), Rational::new(1, 2)),
            Some(Rational::from_integer(0))
        );
    }

    #[test]
    fn overflow_is_none_not_a_panic() {
        let huge = Rational::new(1, i64::MAX);
        let other = Rational::new(1, i64::MAX - 1);
        assert_eq!(checked_mul(huge, other), None);
        assert_eq!(checked_add(huge, other), None);
    }
}
