use super::{lerp_color, BORDER_STRONG};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2};

// Natural Earth 1:50m land minus lakes, coastlines and national borders (public domain).
// Pre-triangulated tiles, signed little-endian coordinates in 1/180 degree units.
// Regions use Web Mercator. The small setup overview uses unprojected lon/-lat.
const REGIONS: &[u8] = include_bytes!("../../assets/map.bin");
const OVERVIEW: &[u8] = include_bytes!("../../assets/overview.bin");
const UNITS: f32 = 180.0;
const WORLD: f32 = 360.0 * UNITS;

fn project(lat: f64, lon: f64) -> Vec2 {
    let y = lat
        .clamp(-85.0511287, 85.0511287)
        .to_radians()
        .tan()
        .asinh();
    Vec2::new(lon as f32, -y.to_degrees() as f32) * UNITS
}

fn take<const N: usize>(data: &mut &[u8]) -> [u8; N] {
    let (bytes, rest) = data.split_first_chunk().expect("bundled vector map");
    *data = rest;
    *bytes
}

fn point(data: &mut &[u8]) -> Vec2 {
    Vec2::new(
        i16::from_le_bytes(take(data)) as f32,
        i16::from_le_bytes(take(data)) as f32,
    )
}

// Each tile has a bounding box and byte length, so offscreen geometry stays encoded.
fn tiles(mut data: &[u8]) -> impl Iterator<Item = (Rect, &[u8])> {
    std::iter::from_fn(move || {
        if data.is_empty() {
            return None;
        }
        let bounds = Rect::from_min_max(point(&mut data).to_pos2(), point(&mut data).to_pos2());
        let len = u32::from_le_bytes(take(&mut data)) as usize;
        let (tile, rest) = data.split_at(len);
        data = rest;
        Some((bounds, tile))
    })
}

fn paint_tile(
    p: &Painter,
    mut tile: &[u8],
    origin: Pos2,
    scale: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let vertices = u16::from_le_bytes(take(&mut tile)) as usize;
    let indices = u32::from_le_bytes(take(&mut tile)) as usize;
    let mut land = Mesh::default();
    land.vertices.reserve(vertices);
    for _ in 0..vertices {
        land.colored_vertex(origin + point(&mut tile) * scale, fill);
    }
    land.indices
        .extend((0..indices).map(|_| u16::from_le_bytes(take(&mut tile)) as u32));
    p.add(Shape::mesh(land));

    // Coalesce subpixel segments before stroking: dense inlets otherwise create
    // overlapping joins that look like bright specks at desktop zoom.
    if stroke.is_empty() {
        return;
    }
    let pixel = 1.0 / p.pixels_per_point();
    let mut outline = Mesh::default();
    let mut path = egui::epaint::tessellator::Path::default();
    let mut points = Vec::new();
    let stroke = stroke.into();
    while !tile.is_empty() {
        let count = u16::from_le_bytes(take(&mut tile));
        points.clear();
        let mut last = origin + point(&mut tile) * scale;
        points.push(last);
        for i in 1..count {
            let next = origin + point(&mut tile) * scale;
            if i + 1 == count || next.distance_sq(last) >= pixel * pixel {
                points.push(next);
                last = next;
            }
        }
        if points.len() < 4 && points.first() == points.last() {
            continue;
        }
        // Soften sharp bends without shifting tile endpoints or detaching the
        // stroke from the shoreline. Use the original neighbours on both sides.
        let mut previous = points[0];
        for i in 1..points.len() - 1 {
            let current = points[i];
            let bend = (previous - current) + (points[i + 1] - current);
            let offset = bend * 0.2;
            points[i] += if offset.length_sq() > 0.45 * 0.45 {
                offset.normalized() * 0.45
            } else {
                offset
            };
            previous = current;
        }
        // Island paths already repeat the first point. Only egui's open stroke
        // bevels acute corners instead of extending the miter into the sea.
        path.clear();
        path.add_open_points(&points);
        path.stroke_open(pixel, &stroke, &mut outline);
    }
    p.add(Shape::mesh(outline));
}

pub(super) fn paint(
    p: &Painter,
    rect: Rect,
    marker: Pos2,
    coords: Option<(f64, f64)>,
    zoom: f32,
    accent: Color32,
) {
    if !rect.is_positive() {
        return;
    }
    let (data, origin, scale) = if let Some((lat, lon)) = coords {
        let span = egui::lerp(26.0_f32..=15.0, zoom);
        let scale = rect.width().min(rect.height() * 1.4) / (span * UNITS);
        (REGIONS, marker - project(lat, lon) * scale, scale)
    } else {
        let scale = rect.width().min(rect.height() * 2.4) / WORLD;
        let origin = rect.center() + Vec2::new(0.0, 15.0 * UNITS * scale);
        (OVERVIEW, origin, scale)
    };

    // The existing surface shows through the land and is untouched over open water.
    let ink = lerp_color(BORDER_STRONG, accent, 0.055);
    let fill = ink.gamma_multiply(0.30);
    let stroke = if coords.is_some() {
        let width = (scale * UNITS * 0.18).clamp(0.7, 1.15);
        Stroke::new(width, ink.gamma_multiply(0.55))
    } else {
        Stroke::NONE
    };
    let view = Rect::from_min_max(
        ((rect.min - origin) / scale).to_pos2(),
        ((rect.max - origin) / scale).to_pos2(),
    );
    for (bounds, tile) in tiles(data) {
        // Wrap longitude for relays close to the date line, but never wrap latitude.
        let shift = ((view.center().x - bounds.center().x) / WORLD).round() * WORLD;
        let offset = Vec2::new(shift, 0.0);
        if bounds.translate(offset).intersects(view) {
            paint_tile(p, tile, origin + offset * scale, scale, fill, stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_land(lat: f64, lon: f64) -> bool {
        let location = project(lat, lon).to_pos2();
        tiles(REGIONS).any(|(bounds, mut tile)| {
            if !bounds.contains(location) {
                return false;
            }
            let vertices = u16::from_le_bytes(take(&mut tile));
            let indices = u32::from_le_bytes(take(&mut tile));
            let points: Vec<_> = (0..vertices).map(|_| point(&mut tile).to_pos2()).collect();
            let mut next = || points[u16::from_le_bytes(take(&mut tile)) as usize];
            (0..indices / 3).any(|_| {
                let a = next() - location;
                let b = next() - location;
                let c = next() - location;
                let sides = [a.rot90().dot(b), b.rot90().dot(c), c.rot90().dot(a)];
                sides.iter().all(|&s| s > 0.0) || sides.iter().all(|&s| s < 0.0)
            })
        })
    }

    #[test]
    fn frankfurt_is_on_land_but_water_is_transparent() {
        assert!(on_land(50.11, 8.68));
        assert!(!on_land(55.0, 3.0)); // North Sea
        assert!(!on_land(43.7, -87.0)); // Lake Michigan
    }
}
