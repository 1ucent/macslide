//! Screen-blur pipeline.
//!
//! The captured desktop is shrunk to a small thumbnail, colour-graded and
//! blurred with repeated box-blur passes (a cheap Gaussian approximation).
//! Uploading the tiny result as a linearly-filtered texture and stretching it
//! over the screen gives the heavy, dreamy iOS-style backdrop blur at almost
//! no GPU cost.

/// A floating point RGB picture (channels roughly in `0..=255`).
#[derive(Clone)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub data: Vec<[f32; 3]>,
}

impl Picture {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            data: vec![[0.0; 3]; width * height],
        }
    }
}

/// Width of the thumbnail the screenshot is reduced to before blurring.
pub const TARGET_WIDTH: usize = 240;
/// Box-blur radius (in thumbnail pixels) per pass.
pub const BLUR_RADIUS: usize = 4;
/// Number of box-blur passes (3 passes approximate a Gaussian closely).
pub const BLUR_PASSES: usize = 3;
/// Slight desaturation keeps the backdrop moody instead of neon.
pub const SATURATION: f32 = 0.82;
/// Slight darkening; the rest of the dimming happens with a tint overlay.
pub const BRIGHTNESS: f32 = 0.86;

/// Full pipeline: RGBA screenshot -> small blurred/toned picture.
pub fn process_screenshot(rgba: &[u8], width: usize, height: usize, target_width: usize) -> Picture {
    let mut pic = downsample(rgba, width, height, target_width);
    grade(&mut pic, SATURATION, BRIGHTNESS);
    blur(&pic, BLUR_RADIUS, BLUR_PASSES)
}

/// Area-average downsample. `rgba` must hold `width * height * 4` bytes.
pub fn downsample(rgba: &[u8], width: usize, height: usize, target_width: usize) -> Picture {
    assert!(width > 0 && height > 0, "image must not be empty");
    let tw = target_width.clamp(1, width);
    let th = (((height as f32) * (tw as f32 / width as f32)).round() as usize).max(1);
    let mut out = Picture::new(tw, th);

    for ty in 0..th {
        let y0 = ty * height / th;
        let y1 = (((ty + 1) * height / th).max(y0 + 1)).min(height);
        for tx in 0..tw {
            let x0 = tx * width / tw;
            let x1 = (((tx + 1) * width / tw).max(x0 + 1)).min(width);
            let mut sum = [0f32; 3];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * width + x) * 4;
                    sum[0] += rgba[i] as f32;
                    sum[1] += rgba[i + 1] as f32;
                    sum[2] += rgba[i + 2] as f32;
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as f32;
            out.data[ty * tw + tx] = [sum[0] / n, sum[1] / n, sum[2] / n];
        }
    }
    out
}

/// Scales saturation (towards luminance when `< 1`) and brightness.
pub fn grade(pic: &mut Picture, saturation: f32, brightness: f32) {
    for px in &mut pic.data {
        let luma = 0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2];
        for c in px.iter_mut() {
            *c = (luma + (*c - luma) * saturation) * brightness;
        }
    }
}

/// Separable box blur run `passes` times in both directions.
pub fn blur(pic: &Picture, radius: usize, passes: usize) -> Picture {
    let (w, h) = (pic.width, pic.height);
    let mut cur = pic.clone();
    if radius == 0 || passes == 0 || w == 0 || h == 0 {
        return cur;
    }
    let mut tmp = Picture::new(w, h);
    for _ in 0..passes {
        box_blur_h(&cur.data, &mut tmp.data, w, h, radius);
        box_blur_v(&tmp.data, &mut cur.data, w, h, radius);
    }
    cur
}

fn box_blur_h(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    let ri = r as isize;
    let max_x = w as isize - 1;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let mut acc = [0f32; 3];
        for k in -ri..=ri {
            let idx = k.clamp(0, max_x) as usize;
            for c in 0..3 {
                acc[c] += row[idx][c];
            }
        }
        for x in 0..w {
            dst[y * w + x] = [acc[0] * norm, acc[1] * norm, acc[2] * norm];
            let add = (x as isize + ri + 1).clamp(0, max_x) as usize;
            let rem = (x as isize - ri).clamp(0, max_x) as usize;
            for c in 0..3 {
                acc[c] += row[add][c] - row[rem][c];
            }
        }
    }
}

fn box_blur_v(src: &[[f32; 3]], dst: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
    let norm = 1.0 / (2 * r + 1) as f32;
    let ri = r as isize;
    let max_y = h as isize - 1;
    for x in 0..w {
        let mut acc = [0f32; 3];
        for k in -ri..=ri {
            let idx = k.clamp(0, max_y) as usize;
            for c in 0..3 {
                acc[c] += src[idx * w + x][c];
            }
        }
        for y in 0..h {
            dst[y * w + x] = [acc[0] * norm, acc[1] * norm, acc[2] * norm];
            let add = (y as isize + ri + 1).clamp(0, max_y) as usize;
            let rem = (y as isize - ri).clamp(0, max_y) as usize;
            for c in 0..3 {
                acc[c] += src[add * w + x][c] - src[rem * w + x][c];
            }
        }
    }
}

pub fn mean_luminance(pic: &Picture) -> f32 {
    if pic.data.is_empty() {
        return 0.0;
    }
    let sum: f32 = pic
        .data
        .iter()
        .map(|px| 0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2])
        .sum();
    sum / pic.data.len() as f32
}

/// RGBA bytes ready for texture upload.
pub fn to_rgba(pic: &Picture) -> Vec<u8> {
    let mut out = Vec::with_capacity(pic.data.len() * 4);
    for px in &pic.data {
        out.push(px[0].round().clamp(0.0, 255.0) as u8);
        out.push(px[1].round().clamp(0.0, 255.0) as u8);
        out.push(px[2].round().clamp(0.0, 255.0) as u8);
        out.push(255);
    }
    out
}

/// Fallback backdrop used when the screen cannot be grabbed (secure desktop,
/// lock screen, remote session): a deep night-blue gradient with a soft glow.
pub fn fallback_backdrop(width: usize, height: usize) -> Picture {
    let mut pic = Picture::new(width, height);
    let max_x = width.max(2) - 1;
    let max_y = height.max(2) - 1;
    for y in 0..height {
        let v = y as f32 / max_y as f32;
        for x in 0..width {
            let u = x as f32 / max_x as f32;
            let dx = (u - 0.5) * 1.7;
            let dy = (v - 0.2) * 1.05;
            let glow = (1.0 - (dx * dx + dy * dy).sqrt().min(1.0)).powf(2.4);
            let dim = 0.82 + 0.18 * v;
            pic.data[y * width + x] = [
                (14.0 + 26.0 * glow) * dim,
                (18.0 + 32.0 * glow) * dim,
                (32.0 + 58.0 * glow) * dim,
            ];
        }
    }
    pic
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, color: [u8; 4]) -> Vec<u8> {
        let mut v = Vec::with_capacity(w * h * 4);
        for _ in 0..w * h {
            v.extend_from_slice(&color);
        }
        v
    }

    #[test]
    fn downsample_sizes_and_solid_colour() {
        let src = solid(640, 360, [200, 100, 50, 255]);
        let pic = downsample(&src, 640, 360, 240);
        assert_eq!(pic.width, 240);
        assert_eq!(pic.height, 135);
        assert_eq!(pic.data.len(), 240 * 135);
        for px in &pic.data {
            assert!((px[0] - 200.0).abs() < 0.01);
            assert!((px[1] - 100.0).abs() < 0.01);
            assert!((px[2] - 50.0).abs() < 0.01);
        }
    }

    #[test]
    fn blur_preserves_a_flat_field_and_its_mean() {
        let mut pic = Picture::new(37, 21);
        for px in &mut pic.data {
            *px = [10.0, 120.0, 240.0];
        }
        let blurred = blur(&pic, 4, 3);
        assert_eq!(blurred.data.len(), pic.data.len());
        for (a, b) in blurred.data.iter().zip(pic.data.iter()) {
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 0.001, "flat field must stay flat");
            }
        }
    }

    #[test]
    fn blur_spreads_an_impulse() {
        let mut pic = Picture::new(31, 31);
        for px in &mut pic.data {
            *px = [0.0, 0.0, 0.0];
        }
        pic.data[15 * 31 + 15] = [255.0, 255.0, 255.0];
        let blurred = blur(&pic, 3, 3);
        // centre still brightest, but neighbours within the blur's reach (±9 px
        // for 3 passes of radius 3) must have received light, and the far
        // corner stays untouched
        let centre = blurred.data[15 * 31 + 15][0];
        let near = blurred.data[15 * 31 + 20][0];
        let far = blurred.data[0][0];
        assert!(centre > near, "centre {centre} should beat the 5px neighbour {near}");
        assert!(near > 0.0, "energy must spread outwards");
        assert_eq!(far, 0.0, "the far corner is beyond the blur radius");
    }

    #[test]
    fn zero_radius_blur_is_identity() {
        let mut pic = Picture::new(5, 5);
        for (i, px) in pic.data.iter_mut().enumerate() {
            *px = [i as f32, 2.0, 3.0];
        }
        let out = blur(&pic, 0, 3);
        assert_eq!(out.data, pic.data);
    }

    #[test]
    fn grade_desaturates_and_scales() {
        let mut pic = Picture::new(1, 1);
        pic.data[0] = [200.0, 100.0, 0.0];
        grade(&mut pic, 0.0, 1.0);
        // with saturation 0 all channels equal the luminance
        assert!((pic.data[0][0] - pic.data[0][1]).abs() < 1e-3);
        assert!((pic.data[0][1] - pic.data[0][2]).abs() < 1e-3);

        let mut pic = Picture::new(1, 1);
        pic.data[0] = [100.0, 100.0, 100.0];
        grade(&mut pic, 1.0, 0.5);
        assert!((pic.data[0][0] - 50.0).abs() < 1e-3);
    }

    #[test]
    fn process_screenshot_end_to_end() {
        let w = 480;
        let h = 270;
        let mut src = solid(w, h, [40, 40, 40, 255]);
        // paint a bright square in the middle
        for y in 100..170 {
            for x in 180..300 {
                let i = (y * w + x) * 4;
                src[i] = 255;
                src[i + 1] = 255;
                src[i + 2] = 255;
            }
        }
        let pic = process_screenshot(&src, w, h, TARGET_WIDTH);
        assert_eq!((pic.width, pic.height), (240, 135));
        let luma = mean_luminance(&pic);
        assert!(luma > 10.0 && luma < 200.0);
        // centre (bright square) must be brighter than a corner
        let centre = pic.data[67 * 240 + 120][0];
        let corner = pic.data[2 * 240 + 2][0];
        assert!(centre > corner + 10.0);
        let rgba = to_rgba(&pic);
        assert_eq!(rgba.len(), 240 * 135 * 4);
        assert!(rgba.chunks_exact(4).all(|p| p[3] == 255));
    }

    #[test]
    fn fallback_backdrop_is_not_black() {
        let pic = fallback_backdrop(64, 36);
        assert!(mean_luminance(&pic) > 12.0);
        assert!(pic.data.iter().all(|p| p[2] >= p[0]), "blue-ish night tones");
    }
}

