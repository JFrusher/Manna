//! Pure-Rust, `#![no_std]` arithmetic over `GF(2^8)` with primitive polynomial `0x11D`
//! (`x^8 + x^4 + x^3 + x^2 + 1`) and primitive element `alpha = 2`.

/// Primitive polynomial `x^8 + x^4 + x^3 + x^2 + 1` (0x11D).
const PRIM_POLY: u16 = 0x11D;

const fn build_tables() -> ([u8; 512], [u8; 256]) {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    let mut i = 0usize;
    while i < 255 {
        exp[i] = x as u8;
        exp[i + 255] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= PRIM_POLY;
        }
        i += 1;
    }
    // Wrap-around convenience for exp[510]..exp[511]
    exp[510] = exp[0];
    exp[511] = exp[1];
    (exp, log)
}

const TABLES: ([u8; 512], [u8; 256]) = build_tables();
const EXP: &[u8; 512] = &TABLES.0;
const LOG: &[u8; 256] = &TABLES.1;

/// Addition / subtraction in `GF(2^8)`.
#[inline]
pub const fn add(a: u8, b: u8) -> u8 {
    a ^ b
}

/// Multiplication in `GF(2^8)`.
#[inline]
pub const fn mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        EXP[LOG[a as usize] as usize + LOG[b as usize] as usize]
    }
}

/// Division in `GF(2^8)` (`a / b`, panics if `b == 0`).
#[inline]
pub const fn div(a: u8, b: u8) -> u8 {
    assert!(b != 0, "GF(2^8) division by zero");
    if a == 0 {
        0
    } else {
        EXP[(LOG[a as usize] as usize + 255) - LOG[b as usize] as usize]
    }
}

/// Multiplicative inverse in `GF(2^8)` (`1 / a`).
#[inline]
pub const fn inv(a: u8) -> u8 {
    assert!(a != 0, "GF(2^8) inverse of zero");
    EXP[255 - LOG[a as usize] as usize]
}

/// `alpha^power` in `GF(2^8)`.
#[inline]
pub const fn exp(power: i32) -> u8 {
    let idx = ((power % 255) + 255) % 255;
    EXP[idx as usize]
}

/// `a^power` in `GF(2^8)`.
#[inline]
pub const fn pow(a: u8, power: usize) -> u8 {
    if power == 0 {
        return 1;
    }
    if a == 0 {
        return 0;
    }
    let idx = (LOG[a as usize] as usize * power) % 255;
    EXP[idx]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_axioms_hold() {
        for a in 1u8..=255 {
            assert_eq!(mul(a, inv(a)), 1);
            assert_eq!(div(a, a), 1);
            for b in 1u8..=255 {
                let prod = mul(a, b);
                assert_eq!(div(prod, b), a);
                assert_eq!(div(prod, a), b);
            }
        }
        assert_eq!(mul(0, 123), 0);
        assert_eq!(div(0, 123), 0);
    }
}
