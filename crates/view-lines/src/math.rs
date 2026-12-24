//! Floating point functions that give the same bits on every platform, so the same triangles
//! make the same lines natively and on the web.

pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

pub fn sin_cos(x: f64) -> (f64, f64) {
    libm::sincos(x)
}

pub fn tan(x: f64) -> f64 {
    libm::tan(x)
}

pub fn acos(x: f64) -> f64 {
    libm::acos(x)
}
