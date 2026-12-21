//! Each pane's instances, kept between frames. A pane is drawn again only when its terminal reported a
//! change, its window got an event, or its place, look or the glyph atlas changed. With one pane streaming
//! output, the others then cost a copy instead of a walk over every cell.

use std::collections::HashMap;

use crate::gpu::Instance;
use crate::gpu_images::ImageQuad;
use crate::pane::PaneId;

use super::cells::PaneLook;
use super::draw::Painter;

/// A pane's instances, in the frame's layers: shapes under the images, images, and text over them.
#[derive(Default)]
pub(super) struct Layers {
    pub back: Vec<Instance>,
    pub front: Vec<Instance>,
    pub images: Vec<ImageQuad>,
}

impl Layers {
    fn clear(&mut self) {
        self.back.clear();
        self.front.clear();
        self.images.clear();
    }

    pub fn copy_into(&self, p: &mut Painter) {
        p.back.extend_from_slice(&self.back);
        p.front.extend_from_slice(&self.front);
        p.images.extend(self.images.iter().cloned());
    }
}

/// What a pane's instances were drawn for, besides its terminal's contents.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    look: PaneLook,
    /// The glyph atlas generation: glyphs keep their place in the atlas while it stays the same.
    glyphs: u64,
}

#[derive(Default)]
pub(super) struct PaneCache {
    /// `None` until drawn, and again once something changed.
    key: Option<Key>,
    pub layers: Layers,
}

impl PaneCache {
    /// Whether the instances can be used again for a pane drawn with `look` and atlas generation `glyphs`.
    pub fn is_fresh(&self, look: PaneLook, glyphs: u64) -> bool {
        self.key == Some(Key { look, glyphs })
    }

    /// Empties the cache for a new drawing with `look` and atlas generation `glyphs`.
    pub fn start(&mut self, look: PaneLook, glyphs: u64) {
        self.layers.clear();
        self.key = Some(Key { look, glyphs });
    }
}

#[derive(Default)]
pub(super) struct PaneCaches(HashMap<PaneId, PaneCache>);

impl PaneCaches {
    /// The pane's cache, taken out while it is drawn (an empty one if it has none).
    pub fn take(&mut self, id: PaneId) -> PaneCache {
        self.0.remove(&id).unwrap_or_default()
    }

    pub fn put(&mut self, id: PaneId, cache: PaneCache) {
        self.0.insert(id, cache);
    }

    pub fn invalidate(&mut self, id: PaneId) {
        if let Some(cache) = self.0.get_mut(&id) {
            cache.key = None;
        }
    }

    pub fn invalidate_all(&mut self) {
        for cache in self.0.values_mut() {
            cache.key = None;
        }
    }

    /// Drops the caches of panes that aren't on screen, such as those in other tabs.
    pub fn keep(&mut self, on_screen: impl Fn(&PaneId) -> bool) {
        self.0.retain(|id, _| on_screen(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Rect;

    fn look() -> PaneLook {
        PaneLook { area: Rect::new(0.0, 0.0, 100.0, 50.0), focused: true, alpha: 1.0 }
    }

    fn drawn(caches: &mut PaneCaches, id: PaneId) {
        let mut cache = caches.take(id);
        cache.start(look(), 1);
        caches.put(id, cache);
    }

    #[test]
    fn an_empty_cache_is_not_fresh() {
        assert!(!PaneCache::default().is_fresh(look(), 1));
    }

    #[test]
    fn a_drawn_pane_is_kept_while_nothing_changes() {
        let mut caches = PaneCaches::default();
        drawn(&mut caches, 7);
        assert!(caches.take(7).is_fresh(look(), 1));
    }

    #[test]
    fn its_own_change_redraws_only_that_pane() {
        let mut caches = PaneCaches::default();
        drawn(&mut caches, 1);
        drawn(&mut caches, 2);
        caches.invalidate(1);
        assert!(!caches.take(1).is_fresh(look(), 1));
        assert!(caches.take(2).is_fresh(look(), 1));
    }

    #[test]
    fn a_window_event_redraws_every_pane() {
        let mut caches = PaneCaches::default();
        drawn(&mut caches, 1);
        drawn(&mut caches, 2);
        caches.invalidate_all();
        assert!(!caches.take(1).is_fresh(look(), 1));
        assert!(!caches.take(2).is_fresh(look(), 1));
    }

    #[test]
    fn a_new_look_or_atlas_redraws() {
        let mut caches = PaneCaches::default();
        drawn(&mut caches, 1);
        let cache = caches.take(1);
        assert!(!cache.is_fresh(look(), 2));
        assert!(!cache.is_fresh(PaneLook { alpha: 0.6, ..look() }, 1));
        assert!(!cache.is_fresh(PaneLook { area: Rect::new(0.0, 0.0, 90.0, 50.0), ..look() }, 1));
        assert!(!cache.is_fresh(PaneLook { focused: false, ..look() }, 1));
    }

    #[test]
    fn starting_a_drawing_empties_the_layers() {
        let mut cache = PaneCache::default();
        cache.layers.back.push(Instance::rect(Rect::new(0.0, 0.0, 1.0, 1.0), [1.0; 4]));
        cache.start(look(), 1);
        assert!(cache.layers.back.is_empty());
    }

    #[test]
    fn panes_off_screen_are_dropped() {
        let mut caches = PaneCaches::default();
        drawn(&mut caches, 1);
        drawn(&mut caches, 2);
        caches.keep(|id| *id == 2);
        assert!(!caches.take(1).is_fresh(look(), 1));
        assert!(caches.take(2).is_fresh(look(), 1));
    }
}
