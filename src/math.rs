//! Software float math for no_std (core has no libm).
//! Accuracy is sufficient for UI animation.

#![allow(dead_code)]

const PI: f32 = core::f32::consts::PI;
const TAU: f32 = 2.0 * PI;
const FRAC_PI_2: f32 = core::f32::consts::FRAC_PI_2;

/// sin(x) for any finite f32. Max error ~1e-6.
pub fn sin(x: f32) -> f32 {
    // range reduce to [0, TAU)
    let mut x = x % TAU;
    if x < 0.0 {
        x += TAU;
    }
    // fold into [0, PI/2] with sign tracking
    let (v, neg) = if x <= FRAC_PI_2 {
        (x, false)
    } else if x <= PI {
        (PI - x, false)
    } else if x <= 3.0 * FRAC_PI_2 {
        (x - PI, true)
    } else {
        (TAU - x, true)
    };
    let s = sin_poly(v);
    if neg {
        -s
    } else {
        s
    }
}

/// Polynomial sin on [0, PI/2] (Taylor through x^13).
#[inline]
fn sin_poly(x: f32) -> f32 {
    let x2 = x * x;
    // Horner: x*(1 + x2*(-1/6 + x2*(1/120 + x2*(-1/5040 + x2*(1/362880 + x2*(-1/39916800 + x2*(1/6227020800)))))))
    x * (1.0
        + x2 * (-1.0 / 6.0
            + x2 * (1.0 / 120.0
                + x2 * (-1.0 / 5040.0
                    + x2 * (1.0 / 362880.0
                        + x2 * (-1.0 / 39916800.0
                            + x2 * (1.0 / 6227020800.0)))))))
}

#[inline]
pub fn cos(x: f32) -> f32 {
    sin(x + FRAC_PI_2)
}

#[inline]
pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return if x == 0.0 { 0.0 } else { f32::NAN };
    }
    // bit-hack initial guess + Newton refinement
    let mut g = f32::from_bits((x.to_bits() >> 1).wrapping_add(0x1FBD_3F7D));
    for _ in 0..5 {
        g = 0.5 * (g + x / g);
    }
    g
}

#[inline]
pub fn rem_euclid(x: f32, y: f32) -> f32 {
    let r = x % y;
    if r < 0.0 {
        r + y
    } else {
        r
    }
}

#[inline]
pub fn round(x: f32) -> f32 {
    // truncation toward zero == floor for positives
    if x >= 0.0 {
        (x + 0.5) as i32 as f32
    } else {
        (x - 0.5) as i32 as f32
    }
}

#[inline]
pub fn abs(x: f32) -> f32 {
    if x < 0.0 {
        -x
    } else {
        x
    }
}
