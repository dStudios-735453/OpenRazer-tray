//! Procedural tray icon: a circular battery gauge.
//!
//! The ring is the battery: the filled arc shrinks as the level drops, its
//! color follows the desktop scheme (blue while charging, green/amber/red for
//! the level), and the percentage is drawn in the middle. Several sizes are
//! rendered so the tray host can pick one; everything is supersampled for
//! smooth edges and no font or image assets are needed.

use eframe::egui::Color32;
use ksni::Icon;

use crate::theme::Palette;

const SIZES: [i32; 4] = [22, 24, 32, 48];
/// Supersampling factor; the canvas is rendered at `size * SUPERSAMPLE` and
/// box-filtered down, which anti-aliases the circle and gives the tiny digits
/// a chance to be readable.
const SUPERSAMPLE: i32 = 4;

pub fn render(battery: Option<u8>, charging: bool, palette: &Palette) -> Vec<Icon> {
    SIZES
        .iter()
        .map(|&size| render_size(size, battery, charging, palette))
        .collect()
}

pub fn render_size(size: i32, battery: Option<u8>, charging: bool, palette: &Palette) -> Icon {
    let size = size.max(8);
    let px = size * SUPERSAMPLE;
    let mut canvas = Canvas::new(px);

    let center = px as f32 / 2.0;
    let outer = center - SUPERSAMPLE as f32 * 0.4;
    let thickness = (outer * 0.34).max(SUPERSAMPLE as f32 * 0.8);
    let inner = (outer - thickness).max(SUPERSAMPLE as f32 * 0.5);

    let fill = argb(palette.battery_color(battery, charging));
    let track = argb(with_alpha(palette.text, 70));
    let sweep = battery.map(|percent| std::f32::consts::TAU * f32::from(percent.min(100)) / 100.0);

    for y in 0..px {
        for x in 0..px {
            let dx = x as f32 + 0.5 - center;
            let dy = y as f32 + 0.5 - center;
            let distance = dx.hypot(dy);
            if distance > outer || distance < inner {
                continue;
            }

            let color = match sweep {
                Some(angle) if angle >= std::f32::consts::TAU - 0.001 => fill,
                Some(angle) => {
                    let mut position = dy.atan2(dx) + std::f32::consts::FRAC_PI_2;
                    if position < 0.0 {
                        position += std::f32::consts::TAU;
                    }
                    if position <= angle {
                        fill
                    } else {
                        track
                    }
                }
                None => track,
            };
            canvas.set(x, y, color);
        }
    }

    let label = match battery {
        // The `%` sign only fits once the icon is large enough.
        Some(percent) if size >= 32 => format!("{percent}%"),
        Some(percent) => percent.to_string(),
        None => "?".to_string(),
    };
    let text = if battery.is_some() {
        argb(palette.text)
    } else {
        argb(palette.text_weak)
    };
    draw_text(&mut canvas, &label, center, inner, text);

    canvas.into_icon(size)
}

fn argb(color: Color32) -> [u8; 4] {
    let [r, g, b, a] = color.to_array();
    [a, r, g, b]
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

const GLYPHS: [(char, [u8; 5]); 12] = [
    ('0', [0b111, 0b101, 0b101, 0b101, 0b111]),
    ('1', [0b010, 0b110, 0b010, 0b010, 0b111]),
    ('2', [0b111, 0b001, 0b111, 0b100, 0b111]),
    ('3', [0b111, 0b001, 0b111, 0b001, 0b111]),
    ('4', [0b101, 0b101, 0b111, 0b001, 0b001]),
    ('5', [0b111, 0b100, 0b111, 0b001, 0b111]),
    ('6', [0b111, 0b100, 0b111, 0b101, 0b111]),
    ('7', [0b111, 0b001, 0b001, 0b010, 0b010]),
    ('8', [0b111, 0b101, 0b111, 0b101, 0b111]),
    ('9', [0b111, 0b101, 0b111, 0b001, 0b111]),
    ('%', [0b101, 0b001, 0b010, 0b100, 0b101]),
    ('?', [0b111, 0b001, 0b011, 0b000, 0b010]),
];

fn glyph(c: char) -> [u8; 5] {
    GLYPHS
        .iter()
        .find(|(candidate, _)| *candidate == c)
        .map(|(_, rows)| *rows)
        .unwrap_or([0b111, 0b101, 0b101, 0b101, 0b111])
}

/// Draw `text` centred in the circle hole, using the largest integer scale
/// that fits. Coordinates are in supersampled pixels.
fn draw_text(canvas: &mut Canvas, text: &str, center: f32, radius: f32, color: [u8; 4]) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return;
    }

    let available = (2.0 * radius - 2.0 * SUPERSAMPLE as f32).max(1.0) as i32;
    let len = chars.len() as i32;
    let mut scale = (available / 5).max(1);
    while scale > 1 && (4 * len - 1) * scale > available {
        scale -= 1;
    }

    let text_width = (4 * len - 1) * scale;
    let text_height = 5 * scale;
    let start_x = (center - text_width as f32 / 2.0).round() as i32;
    let start_y = (center - text_height as f32 / 2.0).round() as i32;

    for (index, c) in chars.into_iter().enumerate() {
        let rows = glyph(c);
        let glyph_x = start_x + index as i32 * 4 * scale;
        for (row, bits) in rows.iter().enumerate() {
            for col in 0..3 {
                if bits & (1 << (2 - col)) != 0 {
                    canvas.fill_rect(
                        glyph_x + col * scale,
                        start_y + row as i32 * scale,
                        glyph_x + (col + 1) * scale,
                        start_y + (row as i32 + 1) * scale,
                        color,
                    );
                }
            }
        }
    }
}

struct Canvas {
    width: i32,
    height: i32,
    data: Vec<u8>,
}

impl Canvas {
    fn new(size: i32) -> Self {
        Self {
            width: size,
            height: size,
            data: vec![0; (size * size * 4) as usize],
        }
    }

    fn set(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        let index = ((y * self.width + x) * 4) as usize;
        self.data[index..index + 4].copy_from_slice(&color);
    }

    /// Fill the half-open rectangle `[x0, x1) x [y0, y1)`.
    fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 4]) {
        for y in y0.max(0)..y1.min(self.height) {
            for x in x0.max(0)..x1.min(self.width) {
                self.set(x, y, color);
            }
        }
    }

    /// Box-filter the supersampled canvas down to `size` pixels.
    ///
    /// Colors are alpha-weighted so the transparent background does not bleed
    /// dark fringes into the edges.
    fn into_icon(self, size: i32) -> Icon {
        let factor = (self.width / size).max(1);
        let mut data = vec![0u8; (size * size * 4) as usize];

        for y in 0..size {
            for x in 0..size {
                let mut alpha = 0u32;
                let mut red = 0u32;
                let mut green = 0u32;
                let mut blue = 0u32;

                for sy in 0..factor {
                    for sx in 0..factor {
                        let index =
                            (((y * factor + sy) * self.width + (x * factor + sx)) * 4) as usize;
                        let [a, r, g, b] = [
                            self.data[index],
                            self.data[index + 1],
                            self.data[index + 2],
                            self.data[index + 3],
                        ];
                        alpha += u32::from(a);
                        red += u32::from(r) * u32::from(a);
                        green += u32::from(g) * u32::from(a);
                        blue += u32::from(b) * u32::from(a);
                    }
                }

                let count = (factor * factor) as u32;
                let alpha = alpha / count;
                let target = ((y * size + x) * 4) as usize;
                if alpha > 0 {
                    let weight = alpha * count;
                    data[target] = alpha as u8;
                    data[target + 1] = (red / weight) as u8;
                    data[target + 2] = (green / weight) as u8;
                    data[target + 3] = (blue / weight) as u8;
                }
            }
        }

        Icon {
            width: size,
            height: size,
            data,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(icon: &Icon, color: Color32) -> usize {
        let target = argb(color);
        icon.data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| **px == target)
            .count()
    }

    #[test]
    fn renders_every_size_with_valid_buffer() {
        let palette = Palette::from_visuals(&eframe::egui::Visuals::dark());
        for size in SIZES {
            let icon = render_size(size, Some(40), false, &palette);
            assert_eq!(icon.width, size);
            assert_eq!(icon.height, size);
            assert_eq!(icon.data.len(), (size * size * 4) as usize);
        }
    }

    #[test]
    fn charging_uses_the_active_color() {
        let palette = Palette::from_visuals(&eframe::egui::Visuals::dark());
        let plain = render_size(48, Some(90), false, &palette);
        let charging = render_size(48, Some(90), true, &palette);
        assert!(count(&plain, palette.positive) > 0);
        assert_eq!(count(&plain, palette.active), 0);
        assert!(count(&charging, palette.active) > 0);
        assert_ne!(plain.data, charging.data);
    }

    #[test]
    fn level_changes_the_filled_portion() {
        let palette = Palette::from_visuals(&eframe::egui::Visuals::dark());
        let low = render_size(48, Some(5), false, &palette);
        let high = render_size(48, Some(95), false, &palette);
        assert!(count(&low, palette.negative) > 0);
        assert!(count(&high, palette.positive) > 0);
        assert_ne!(low.data, high.data);
    }

    #[test]
    fn unknown_battery_draws_a_dim_ring_and_question_mark() {
        let palette = Palette::from_visuals(&eframe::egui::Visuals::dark());
        let icon = render_size(48, None, false, &palette);
        assert!(count(&icon, palette.text_weak) > 0);
        assert_eq!(count(&icon, palette.positive), 0);
    }

    #[test]
    fn percentage_is_drawn_inside_the_ring() {
        let palette = Palette::from_visuals(&eframe::egui::Visuals::dark());
        let icon = render_size(48, Some(40), false, &palette);
        // Pixels in the middle of the icon must be part of the digits, not
        // the ring or the transparent background.
        let center = (icon.width / 2) as usize;
        let mut opaque_center_pixels = 0;
        for y in center.saturating_sub(4)..center + 5 {
            for x in center.saturating_sub(8)..center + 9 {
                let index = (y * icon.width as usize + x) * 4;
                if icon.data[index] > 128 {
                    opaque_center_pixels += 1;
                }
            }
        }
        assert!(opaque_center_pixels > 8);
    }

    #[test]
    fn buffer_is_argb_and_transparent_at_the_corners() {
        let palette = Palette::from_visuals(&eframe::egui::Visuals::dark());
        let icon = render_size(22, Some(40), false, &palette);
        assert_eq!(icon.data[3], 0);
        let pixels = icon.data.as_chunks::<4>().0;
        assert!(pixels.iter().any(|px| px[0] == 255));
        assert!(pixels.iter().any(|px| px[0] == 0));
    }

    #[test]
    fn full_battery_fills_the_whole_ring() {
        let palette = Palette::from_visuals(&eframe::egui::Visuals::dark());
        let icon = render_size(48, Some(100), false, &palette);
        assert!(count(&icon, palette.positive) > 0);
        // No part of the ring is left as the dim track.
        let track = with_alpha(palette.text, 70);
        assert_eq!(count(&icon, track), 0);
    }
}
