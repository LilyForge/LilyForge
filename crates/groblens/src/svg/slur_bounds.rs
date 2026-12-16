// SPDX-License-Identifier: MIT OR Apache-2.0

//! Bounds of LilyPond's rendered slur paths. This deliberately accepts only the M/L/C/Z
//! vocabulary used by its solid and dashed slurs; unsupported or malformed geometry returns
//! no bounds, never a partial box. Curves are transformed before finding their extrema.

use super::parse::{parse_transform_attr, Affine2};

/// A rendered bounding box in absolute SVG user units (Y increases down the page).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgBounds {
    /// Minimum X and Y.
    pub min: (f64, f64),
    /// Maximum X and Y.
    pub max: (f64, f64),
}

impl SvgBounds {
    fn point(point: (f64, f64)) -> Self {
        Self {
            min: point,
            max: point,
        }
    }

    fn include(&mut self, point: (f64, f64)) {
        self.min.0 = self.min.0.min(point.0);
        self.min.1 = self.min.1.min(point.1);
        self.max.0 = self.max.0.max(point.0);
        self.max.1 = self.max.1.max(point.1);
    }
}

/// `transform` already includes `node`'s own transform, as in `collect_elements`.
pub(super) fn slur_bounds(node: roxmltree::Node<'_, '_>, transform: Affine2) -> Option<SvgBounds> {
    let mut result = None;
    collect(node, transform, 1.0, false, &mut result)?;
    result.filter(|b| {
        [b.min.0, b.min.1, b.max.0, b.max.1]
            .iter()
            .all(|v| v.is_finite())
    })
}

fn collect(
    node: roxmltree::Node<'_, '_>,
    transform: Affine2,
    inherited_width: f64,
    inherited_stroke: bool,
    result: &mut Option<SvgBounds>,
) -> Option<()> {
    let width = match node.attribute("stroke-width") {
        Some(value) => value.parse::<f64>().ok()?,
        None => inherited_width,
    };
    if !width.is_finite() || width < 0.0 {
        return None;
    }
    let stroke = node
        .attribute("stroke")
        .map_or(inherited_stroke, |value| value != "none");
    match node.tag_name().name() {
        "path" => {
            let mut bounds = path_bounds(node.attribute("d")?, transform)?;
            if stroke {
                // Slurs use round joins/caps; transformed circle radii give each axis's padding.
                let pad_x = width * transform.a.hypot(transform.c) / 2.0;
                let pad_y = width * transform.b.hypot(transform.d) / 2.0;
                bounds.min.0 -= pad_x;
                bounds.max.0 += pad_x;
                bounds.min.1 -= pad_y;
                bounds.max.1 += pad_y;
            }
            if let Some(combined) = result {
                combined.include(bounds.min);
                combined.include(bounds.max);
            } else {
                *result = Some(bounds);
            }
        }
        "g" | "a" => {
            for child in node.children().filter(roxmltree::Node::is_element) {
                // A nested tagged group belongs to another grob.
                if child.attribute("data-grob-type").is_some() {
                    continue;
                }
                let own = child
                    .attribute("transform")
                    .map_or(Affine2::identity(), parse_transform_attr);
                collect(child, transform.compose(&own), width, stroke, result)?;
            }
        }
        _ => return None,
    }
    Some(())
}

struct PathReader<'a>(&'a str);

impl PathReader<'_> {
    fn separators(&mut self) {
        self.0 = self
            .0
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }

    fn number(&mut self) -> Option<f64> {
        self.separators();
        let bytes = self.0.as_bytes();
        let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        if bytes.get(end) == Some(&b'.') {
            end += 1;
            while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            end += 1;
            if matches!(bytes.get(end), Some(b'+' | b'-')) {
                end += 1;
            }
            while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
        }
        let value: f64 = self.0.get(..end)?.parse().ok()?;
        self.0 = &self.0[end..];
        value.is_finite().then_some(value)
    }

    fn point(&mut self, origin: (f64, f64)) -> Option<(f64, f64)> {
        Some((self.number()? + origin.0, self.number()? + origin.1))
    }
}

fn path_bounds(data: &str, transform: Affine2) -> Option<SvgBounds> {
    if !matches!(data.trim_start().as_bytes().first(), Some(b'M' | b'm')) {
        return None;
    }
    let mut reader = PathReader(data);
    let mut command = b'M';
    let mut current = (0.0, 0.0);
    let mut start = None;
    let mut bounds: Option<SvgBounds> = None;
    loop {
        reader.separators();
        let Some(&next) = reader.0.as_bytes().first() else {
            break;
        };
        if next.is_ascii_alphabetic() {
            command = next;
            reader.0 = &reader.0[1..];
        } else if matches!(command, b'Z' | b'z') {
            return None;
        }
        let origin = if command.is_ascii_lowercase() {
            current
        } else {
            (0.0, 0.0)
        };
        match command {
            b'M' | b'm' => {
                current = reader.point(origin)?;
                start = Some(current);
                command = if command == b'M' { b'L' } else { b'l' };
            }
            b'L' | b'l' | b'C' | b'c' | b'Z' | b'z' => {
                let subpath_start = start?;
                let first = transform.apply(current.0, current.1);
                let output = bounds.get_or_insert_with(|| SvgBounds::point(first));
                output.include(first);
                if matches!(command, b'C' | b'c') {
                    let control1 = reader.point(origin)?;
                    let control2 = reader.point(origin)?;
                    current = reader.point(origin)?;
                    include_cubic(
                        output,
                        [
                            first,
                            transform.apply(control1.0, control1.1),
                            transform.apply(control2.0, control2.1),
                            transform.apply(current.0, current.1),
                        ],
                    );
                } else {
                    current = if matches!(command, b'Z' | b'z') {
                        subpath_start
                    } else {
                        reader.point(origin)?
                    };
                    output.include(transform.apply(current.0, current.1));
                }
            }
            _ => return None,
        }
    }
    bounds.filter(|b| {
        [b.min.0, b.min.1, b.max.0, b.max.1]
            .iter()
            .all(|v| v.is_finite())
    })
}

fn include_cubic(bounds: &mut SvgBounds, points: [(f64, f64); 4]) {
    bounds.include(points[3]);
    for values in [points.map(|p| p.0), points.map(|p| p.1)] {
        let [p0, p1, p2, p3] = values;
        // The derivative divided by three: a*t^2 + b*t + c.
        let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
        let b = 2.0 * (p0 - 2.0 * p1 + p2);
        let c = p1 - p0;
        let roots = if a.abs() <= f64::EPSILON {
            if b.abs() <= f64::EPSILON {
                continue;
            }
            [-c / b, -c / b]
        } else {
            let discriminant = b * b - 4.0 * a * c;
            if discriminant < 0.0 {
                continue;
            }
            let root = discriminant.sqrt();
            [(-b + root) / (2.0 * a), (-b - root) / (2.0 * a)]
        };
        for t in roots {
            if t > 0.0 && t < 1.0 {
                let u = 1.0 - t;
                let evaluate = |axis: [f64; 4]| {
                    u.powi(3) * axis[0]
                        + 3.0 * u * u * t * axis[1]
                        + 3.0 * u * t * t * axis[2]
                        + t.powi(3) * axis[3]
                };
                bounds.include((evaluate(points.map(|p| p.0)), evaluate(points.map(|p| p.1))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn cubic_bounds_use_curve_extrema_not_control_points() {
        let bounds = path_bounds("M0 0C0 4 8 4 8 0L0 0z", Affine2::identity()).unwrap();
        assert_eq!(
            bounds,
            SvgBounds {
                min: (0.0, 0.0),
                max: (8.0, 3.0)
            }
        );
    }

    #[test]
    fn relative_commands_repeated_segments_and_svg_numbers() {
        let absolute = path_bounds("M1 2C1 6 9 6 9 2L11 2 11 -2z", Affine2::identity());
        let relative = path_bounds("m1,2c0,4 8,4 8,0l2e0,0 0-4z", Affine2::identity());
        assert_eq!(absolute, relative);
        assert!(absolute.is_some());
    }

    #[test]
    fn transformed_curve_has_absolute_bounds() {
        let bounds = path_bounds(
            "M0 0C0 4 8 4 8 0",
            Affine2 {
                a: 0.0,
                b: 2.0,
                c: -3.0,
                d: 0.0,
                e: 10.0,
                f: 20.0,
            },
        )
        .unwrap();
        assert_eq!(
            bounds,
            SvgBounds {
                min: (1.0, 20.0),
                max: (10.0, 36.0)
            }
        );
    }

    #[test]
    fn unsupported_or_malformed_paths_never_return_partial_bounds() {
        for data in [
            "M0 0L1 1Q2 2 3 3",
            "M0 0C1 2",
            "M0 0L1e999 2",
            "M0 0",
            "M0 0L1 1z2 2",
            "L1 1",
            "0 0L1 1",
        ] {
            assert!(path_bounds(data, Affine2::identity()).is_none(), "{data}");
        }
    }

    #[test]
    fn nested_transforms_strokes_sibling_paths_and_other_grobs() {
        let document = roxmltree::Document::parse(r#"<g><a><g transform="translate(10,20)"><path stroke="currentColor" stroke-width="0.1" d="M0 0C0 4 8 4 8 0"/><g transform="translate(20,0)"><path d="M0 0C0 4 8 4 8 0"/></g></g></a><g data-grob-type="NoteHead"><path d="M100 100L200 200"/></g></g>"#).unwrap();
        let bounds = slur_bounds(document.root_element(), Affine2::identity()).unwrap();
        assert_eq!(
            bounds,
            SvgBounds {
                min: (9.95, 19.95),
                max: (38.0, 23.05)
            }
        );
    }
}
