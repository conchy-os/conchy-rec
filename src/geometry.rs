use std::fmt;
use std::str::FromStr;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// Screen region geometry in `X,Y WxH` format, compatible with `conchy-shot --select` and `slurp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Geometry {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Return H.264-compatible even dimensions (rounded down to an even integer, minimum 2).
    pub const fn even_dimensions(&self) -> (u32, u32) {
        let w = if self.width < 2 { 2 } else { self.width & !1 };
        let h = if self.height < 2 { 2 } else { self.height & !1 };
        (w, h)
    }

    /// Format as `X,Y WxH`.
    pub fn format_slurp(&self) -> String {
        format!("{},{} {}x{}", self.x, self.y, self.width, self.height)
    }
}

impl fmt::Display for Geometry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{} {}x{}", self.x, self.y, self.width, self.height)
    }
}

impl FromStr for Geometry {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        let trimmed = input.trim();
        let mut parts = trimmed.split_whitespace();
        let origin = match parts.next() {
            Some(o) => o,
            None => bail!("empty geometry string; expected 'X,Y WxH'"),
        };
        let dims = match parts.next() {
            Some(d) => d,
            None => bail!("missing dimensions in geometry '{trimmed}'; expected 'X,Y WxH'"),
        };
        if parts.next().is_some() {
            bail!("unexpected trailing tokens in geometry '{trimmed}'; expected 'X,Y WxH'");
        }

        let (x_str, y_str) = origin
            .split_once(',')
            .ok_or_else(|| anyhow::anyhow!("invalid origin '{origin}'; expected 'X,Y'"))?;
        let x: i32 = x_str
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid X coordinate '{x_str}'"))?;
        let y: i32 = y_str
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid Y coordinate '{y_str}'"))?;

        let (w_str, h_str) = dims
            .split_once('x')
            .ok_or_else(|| anyhow::anyhow!("invalid dimensions '{dims}'; expected 'WxH'"))?;
        let width: u32 = w_str
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid width '{w_str}'"))?;
        let height: u32 = h_str
            .parse()
            .map_err(|_| anyhow::anyhow!("invalid height '{h_str}'"))?;

        if width == 0 || height == 0 {
            bail!("geometry dimensions must be positive, got {width}x{height}");
        }

        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_negative_geometry() {
        let g: Geometry = "100,200 1280x720".parse().unwrap();
        assert_eq!(g, Geometry::new(100, 200, 1280, 720));
        assert_eq!(g.to_string(), "100,200 1280x720");

        let neg: Geometry = "  -1920,-40  640x480 \n".parse().unwrap();
        assert_eq!(neg, Geometry::new(-1920, -40, 640, 480));
        assert_eq!(neg.format_slurp(), "-1920,-40 640x480");
        assert_eq!(neg.to_string().parse::<Geometry>().unwrap(), neg);
    }

    #[test]
    fn computes_even_dimensions() {
        assert_eq!(
            Geometry::new(0, 0, 1920, 1080).even_dimensions(),
            (1920, 1080)
        );
        assert_eq!(
            Geometry::new(0, 0, 1919, 1079).even_dimensions(),
            (1918, 1078)
        );
        assert_eq!(Geometry::new(0, 0, 1, 1).even_dimensions(), (2, 2));
    }

    #[test]
    fn rejects_invalid_geometry() {
        for bad in [
            "",
            "   ",
            "100,200",
            "100,200 1280x720 extra",
            "100:200 1280x720",
            "100,200 1280*720",
            "100,200 0x720",
            "100,200 1280x0",
            "100,200 -10x720",
            "abc,200 1280x720",
        ] {
            assert!(
                bad.parse::<Geometry>().is_err(),
                "expected error for '{bad}'"
            );
        }
    }
}
