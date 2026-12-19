use crate::shot::{Info, Shot};

/// How two shots of the same size differ.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// Pixels whose largest channel difference is above the tolerance.
    pub differing: usize,
    /// The largest difference of any channel of any pixel.
    pub largest: u8,
    /// The smallest rectangle around the pixels above the tolerance, as left, top, right and bottom.
    pub region: Option<[u32; 4]>,
    /// The first shot faded, with pixels above the tolerance in red and the others that differ in amber.
    pub image: Shot,
}

impl Difference {
    /// Whether no pixel differs above the tolerance.
    #[must_use]
    pub const fn matches(&self) -> bool {
        self.differing == 0
    }
}

impl std::fmt::Display for Difference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} px, max {}", self.differing, self.largest)
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CompareError {
    #[error("The shots differ in size ({0} and {1}), so they cannot be compared pixel by pixel.")]
    Size(String, String),
    #[error("The shots were taken at different scales ({0} and {1}).")]
    Scale(f32, f32),
    #[error("Different renderers drew the shots ({0} and {1}).")]
    Renderer(String, String),
}

const DIFFERS: [u8; 4] = [220, 0, 0, 255];
const WITHIN: [u8; 4] = [255, 170, 0, 255];

/// Compares `a` and `b` pixel by pixel, counting the pixels that differ by more than `tolerance`.
///
/// # Errors
/// Refuses shots of different sizes, and those whose files name different
/// scales or renderers (a ray traced view of another backend among them).
pub fn compare(a: &Shot, b: &Shot, tolerance: u8) -> Result<Difference, CompareError> {
    if (a.width, a.height) != (b.width, b.height) {
        return Err(CompareError::Size(a.describe_size(), b.describe_size()));
    }
    check_info(&a.info, &b.info)?;
    let mut differing = 0;
    let mut largest = 0;
    let mut region: Option<[u32; 4]> = None;
    let mut image = Vec::with_capacity(a.rgba.len());
    let pixels = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0);
    for (index, (pa, pb)) in (0u32..).zip(pixels) {
        let diff = pa
            .iter()
            .zip(pb)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0);
        largest = largest.max(diff);
        let pixel = if diff > tolerance {
            differing += 1;
            let (x, y) = (index % b.width, index / b.width);
            region = Some(region.map_or([x, y, x, y], |[l, t, r, bottom]| {
                [l.min(x), t.min(y), r.max(x), bottom.max(y)]
            }));
            DIFFERS
        } else if diff > 0 {
            WITHIN
        } else {
            faded(*pa)
        };
        image.extend_from_slice(&pixel);
    }
    Ok(Difference {
        differing,
        largest,
        region,
        image: Shot {
            width: a.width,
            height: a.height,
            rgba: image,
            info: a.info.clone(),
        },
    })
}

fn check_info(a: &Info, b: &Info) -> Result<(), CompareError> {
    if let (Some(sa), Some(sb)) = (a.scale, b.scale) {
        if (sa - sb).abs() > f32::EPSILON {
            return Err(CompareError::Scale(sa, sb));
        }
    }
    if let (Some(ra), Some(rb)) = (&a.renderer, &b.renderer) {
        if ra != rb {
            return Err(CompareError::Renderer(ra.clone(), rb.clone()));
        }
    }
    Ok(())
}

/// A pixel three quarters of the way to white, so differences stand out.
const fn faded(p: [u8; 4]) -> [u8; 4] {
    [191 + p[0] / 4, 191 + p[1] / 4, 191 + p[2] / 4, 255]
}
