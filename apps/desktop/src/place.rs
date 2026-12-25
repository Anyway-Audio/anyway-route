// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Chase Fiore

//! Where the window was, for the next start: size, place and zoom, in the app's own folder.

use std::path::Path;

pub const FILE: &str = "window.json";

pub const SMALLEST: (f64, f64) = (480.0, 360.0);

/// In logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Place {
    pub width: f64,
    pub height: f64,
    /// None where the system does not say (Wayland), or not yet moved: the system places it.
    pub at: Option<(f64, f64)>,
    pub maximized: bool,
    pub zoom: f64,
}

impl Default for Place {
    fn default() -> Place {
        Place {
            width: 1200.0,
            height: 800.0,
            at: None,
            maximized: false,
            zoom: 1.0,
        }
    }
}

/// A screen: its corner and size, in logical pixels.
pub type Screen = (f64, f64, f64, f64);

impl Place {
    /// What `folder` holds; the first start's place when that is nothing that can be read.
    pub fn load(folder: &Path) -> Place {
        std::fs::read(folder.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let new = folder.join(format!("{FILE}.new"));
        std::fs::write(&new, serde_json::to_vec(self)?)?;
        std::fs::rename(new, folder.join(FILE))
    }

    /// The place made to fit `screens`: a window on a screen that is gone, or with its title bar
    /// out of reach, is placed by the system.
    pub fn fit(mut self, screens: &[Screen]) -> Place {
        let sane = |v: f64, least: f64, first: f64| {
            if v.is_finite() {
                v.clamp(least, 16384.0)
            } else {
                first
            }
        };
        let first = Place::default();
        self.width = sane(self.width, SMALLEST.0, first.width);
        self.height = sane(self.height, SMALLEST.1, first.height);
        self.zoom = zoomed(self.zoom, 0);
        self.at = self.at.filter(|(x, y)| {
            screens.iter().any(|(sx, sy, sw, sh)| {
                // 100 px of the title bar on it, and the bar itself not above it.
                x + self.width >= sx + 100.0
                    && *x <= sx + sw - 100.0
                    && y >= sy
                    && *y <= sy + sh - 40.0
            })
        });
        self
    }
}

const ZOOMS: [f64; 11] = [0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 3.0];

/// The zoom `steps` larger (or smaller) than `now`, of the steps there are.
pub fn zoomed(now: f64, steps: i32) -> f64 {
    let now = if now.is_finite() { now } else { 1.0 };
    let near = |z: &f64| (z - now).abs();
    let i = (0..ZOOMS.len())
        .min_by(|a, b| near(&ZOOMS[*a]).total_cmp(&near(&ZOOMS[*b])))
        .unwrap_or(4);
    ZOOMS[(i as i32 + steps).clamp(0, ZOOMS.len() as i32 - 1) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Screen = (0.0, 0.0, 1920.0, 1080.0);

    fn at(x: f64, y: f64) -> Place {
        Place {
            at: Some((x, y)),
            ..Place::default()
        }
    }

    #[test]
    fn what_is_saved_is_loaded_again() {
        let folder = std::env::temp_dir().join(format!("anyway-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(Place::load(&folder), Place::default());
        let p = Place {
            zoom: 1.25,
            maximized: true,
            ..at(10.0, 20.0)
        };
        p.save(&folder).unwrap();
        assert_eq!(Place::load(&folder), p);
        std::fs::write(folder.join(FILE), "{ broken").unwrap();
        assert_eq!(Place::load(&folder), Place::default());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_window_whose_screen_is_gone_comes_back_in_sight() {
        assert_eq!(at(100.0, 100.0).fit(&[ONE]).at, Some((100.0, 100.0)));
        let second = at(2500.0, 100.0);
        assert_eq!(
            second.fit(&[ONE, (1920.0, 0.0, 1920.0, 1080.0)]).at,
            second.at
        );
        assert_eq!(second.fit(&[ONE]).at, None);
        assert_eq!(
            at(100.0, -300.0).fit(&[ONE]).at,
            None,
            "title bar above the screen"
        );
        assert_eq!(at(100.0, 100.0).fit(&[]).at, None);
    }

    #[test]
    fn a_size_nobody_can_use_is_not_taken() {
        let p = Place {
            width: 3.0,
            height: f64::NAN,
            zoom: 90.0,
            ..Place::default()
        };
        let p = p.fit(&[ONE]);
        assert_eq!((p.width, p.height, p.zoom), (SMALLEST.0, 800.0, 3.0));
    }

    #[test]
    fn zoom_goes_by_steps_and_ends() {
        assert_eq!(zoomed(1.0, 1), 1.1);
        assert_eq!(zoomed(1.1, -1), 1.0);
        assert_eq!(zoomed(3.0, 1), 3.0);
        assert_eq!(zoomed(0.5, -1), 0.5);
        assert_eq!(zoomed(f64::NAN, 0), 1.0);
    }
}
