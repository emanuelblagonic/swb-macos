//! The zoom of pages: each host keeps its own.

use std::collections::HashMap;

use swb_engine::Url;

use super::App;

/// The levels of the zoom commands.
const LEVELS: [f32; 16] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0,
];

/// The hosts with a zoom other than 100 %.
#[derive(Debug, Default)]
pub(super) struct Zooms(HashMap<String, f32>);

impl Zooms {
    pub(super) fn from_saved(zooms: HashMap<String, f32>) -> Zooms {
        Zooms(zooms)
    }

    pub(super) fn saved(&self) -> &HashMap<String, f32> {
        &self.0
    }

    fn key(url: &Url) -> String {
        url.host_str().unwrap_or(url.scheme()).to_owned()
    }

    fn of(&self, url: &Url) -> f32 {
        self.0.get(&Self::key(url)).copied().unwrap_or(1.0)
    }

    fn set(&mut self, url: &Url, zoom: f32) {
        if zoom == 1.0 {
            self.0.remove(&Self::key(url));
        } else {
            self.0.insert(Self::key(url), zoom);
        }
    }
}

/// The level `step` further than `zoom`; 100 % for the step 0.
fn next_level(zoom: f32, step: i32) -> f32 {
    let further = |level: &&f32| (**level - zoom) * step as f32 > 0.001;
    let next = match step {
        0 => return 1.0,
        1.. => LEVELS.iter().find(further),
        _ => LEVELS.iter().rev().find(further),
    };
    next.copied().unwrap_or(zoom)
}

impl App {
    /// The next larger (1) or smaller (-1) zoom, or 100 % (0), for the host of the
    /// page.
    pub(super) fn zoom_step(&mut self, step: i32) {
        if let Some(url) = self.page.url() {
            self.zooms.set(url, next_level(self.zoom, step));
        }
        self.sync_zoom();
    }

    /// The page has the zoom of its host.
    pub(super) fn sync_zoom(&mut self) {
        let zoom = self.page.url().map_or(1.0, |url| self.zooms.of(url));
        if zoom != self.zoom {
            self.zoom = zoom;
            self.update_viewport();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zoom_goes_by_levels_and_belongs_to_the_host() {
        assert_eq!(next_level(1.0, 1), 1.1);
        assert_eq!(next_level(1.0, -1), 0.9);
        assert_eq!(next_level(4.0, 1), 4.0);
        assert_eq!(next_level(0.25, -1), 0.25);
        assert_eq!(next_level(2.5, 0), 1.0);
        let url = |s| Url::parse(s).expect("a valid URL");
        let mut zooms = Zooms::default();
        zooms.set(&url("https://a.test/x"), 1.5);
        assert_eq!(zooms.of(&url("https://a.test/y")), 1.5);
        assert_eq!(zooms.of(&url("https://b.test/")), 1.0);
        zooms.set(&url("https://a.test/"), 1.0);
        assert!(zooms.0.is_empty());
    }
}
