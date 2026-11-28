//! Resolution-local edge smoothing adapted from Three.js r142 FXAAShader.
//! See THIRD_PARTY_NOTICES.md for attribution and license terms.

use image::{Rgba, RgbaImage};

const EDGE_THRESHOLD: u8 = 51;
const AXIS_THRESHOLD: u8 = 15; // 0.3 * 0.2 * 255, rounded down

fn contrast(a: Rgba<u8>, b: Rgba<u8>) -> u8 {
    (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
}

// WebGL post-processing operates on premultiplied framebuffer colors. Keep
// that representation through filtering, then return straight-alpha RGBA.
pub(super) fn smooth_edges(panel: &RgbaImage) -> RgbaImage {
    let (width, height) = panel.dimensions();
    let mut premultiplied = panel.clone();
    for pixel in premultiplied.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }

    RgbaImage::from_fn(width, height, |x, y| {
        let sample = |dx: i32, dy: i32| {
            let sx = (x as i32 + dx).clamp(0, width as i32 - 1) as u32;
            let sy = (y as i32 + dy).clamp(0, height as i32 - 1) as u32;
            *premultiplied.get_pixel(sx, sy)
        };
        let center = sample(0, 0);
        // Y increases downward here, the reverse of the texture V axis.
        let [north, south, east, west] = [sample(0, 1), sample(0, -1), sample(1, 0), sample(-1, 0)];
        let [n, s, e, w] = [north, south, east, west].map(|pixel| contrast(center, pixel));
        if n.max(s).max(e).max(w) < EDGE_THRESHOLD {
            return *panel.get_pixel(x, y);
        }

        let mut axis = i16::from(n) + i16::from(s) - i16::from(e) - i16::from(w);
        if axis.unsigned_abs() <= u16::from(AXIS_THRESHOLD) {
            let dx = if e > w { 1 } else { -1 };
            let dy = if s > n { -1 } else { 1 };
            let along_x = contrast(center, sample(dx, -dy));
            let along_y = contrast(center, sample(-dx, dy));
            axis = i16::from(along_y) - i16::from(along_x);
            if axis.unsigned_abs() <= u16::from(AXIS_THRESHOLD) {
                return straight_alpha(std::array::from_fn(|i| {
                    let total = f32::from(north[i])
                        + f32::from(south[i])
                        + f32::from(east[i])
                        + f32::from(west[i]);
                    0.6 * f32::from(center[i]) + 0.1 * total
                }));
            }
        }

        let (across, horizontal) = if axis > 0 {
            (if n > s { north } else { south }, true)
        } else {
            (if w > e { west } else { east }, false)
        };
        for (index, distance) in [1, 3, 6, 10, 15].into_iter().enumerate() {
            let (dx, dy) = if horizontal {
                (distance, 0)
            } else {
                (0, distance)
            };
            if [sample(dx, dy), sample(-dx, -dy)]
                .into_iter()
                .any(|end| contrast(end, center) > contrast(end, across))
            {
                let amount = 0.5 * (1.0 - (index as f32 * 0.25).sqrt());
                if amount == 0.0 {
                    break;
                }
                return straight_alpha(std::array::from_fn(|i| {
                    (1.0 - amount) * f32::from(center[i]) + amount * f32::from(across[i])
                }));
            }
        }
        *panel.get_pixel(x, y)
    })
}

fn straight_alpha(rgba: [f32; 4]) -> Rgba<u8> {
    let alpha = rgba[3].round() as u8;
    if alpha == 0 {
        return Rgba([0; 4]);
    }
    Rgba(std::array::from_fn(|i| {
        if i == 3 {
            alpha
        } else {
            (rgba[i].round() * 255.0 / f32::from(alpha)).round() as u8
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_smoothing_preserves_color_at_transparent_edges() {
        let mut input = RgbaImage::new(9, 9);
        input.put_pixel(4, 4, Rgba([255, 0, 0, 255]));
        let filtered = smooth_edges(&input);
        assert_eq!(*filtered.get_pixel(4, 4), Rgba([255, 0, 0, 153]));
        assert_eq!(*filtered.get_pixel(0, 0), Rgba([0, 0, 0, 0]));
        assert!(filtered.pixels().filter(|p| p[3] != 0).all(|p| p[0] == 255));
    }

    #[test]
    fn edge_smoothing_does_not_change_a_flat_area() {
        let input = RgbaImage::from_pixel(9, 9, Rgba([91, 90, 93, 255]));
        assert_eq!(smooth_edges(&input), input);
    }
}
