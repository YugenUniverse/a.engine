//! A stack of same-sized grids composited bottom to top.

use crate::cell::Cell;
use crate::geom::Point;
use crate::grid::{Blend, Grid};

/// One layer of a [`Layers`] stack.
#[derive(Clone, Debug)]
pub struct Layer {
    /// Its cells.
    pub grid: Grid,
    /// How it combines with the layers below.
    pub blend: Blend,
    /// Hidden layers are skipped.
    pub visible: bool,
    /// Shift the whole layer when compositing (scrolling, screen shake).
    pub offset: Point,
}

/// Typical use: 0 = map, 1 = entities, 2 = effects, 3 = UI.
#[derive(Clone, Debug)]
pub struct Layers {
    layers: Vec<Layer>,
}

impl Layers {
    /// `count` transparent layers of `w × h` cells.
    pub fn new(w: i32, h: i32, count: usize) -> Self {
        let layers = (0..count)
            .map(|_| Layer { grid: Grid::transparent(w, h), blend: Blend::Over, visible: true, offset: Point::ZERO })
            .collect();
        Self { layers }
    }

    /// How many layers.
    pub fn len(&self) -> usize {
        self.layers.len()
    }
    /// No layers.
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// The grid of layer `i`. Panics if out of range.
    pub fn grid(&mut self, i: usize) -> &mut Grid {
        &mut self.layers[i].grid
    }
    /// Layer `i`. Panics if out of range.
    pub fn layer(&mut self, i: usize) -> &mut Layer {
        &mut self.layers[i]
    }

    /// Make every layer transparent again.
    pub fn clear(&mut self) {
        for l in &mut self.layers {
            l.grid.clear(Cell::TRANSPARENT);
        }
    }

    /// Composite all visible layers onto `dst`.
    pub fn flatten_onto(&self, dst: &mut Grid) {
        for l in self.layers.iter().filter(|l| l.visible) {
            dst.blit(&l.grid, l.offset, l.blend);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Rgba;
    use crate::geom::pt;

    #[test]
    fn upper_layers_win() {
        let mut ls = Layers::new(3, 1, 2);
        ls.grid(0).print(pt(0, 0), "...", Rgba::GRAY, Rgba::TRANSPARENT);
        ls.grid(1).put(pt(1, 0), '@', Rgba::YELLOW, Rgba::TRANSPARENT);
        let mut out = Grid::new(3, 1);
        ls.flatten_onto(&mut out);
        assert_eq!(out.to_text(), ".@.\n");
        ls.layer(1).visible = false;
        let mut out = Grid::new(3, 1);
        ls.flatten_onto(&mut out);
        assert_eq!(out.to_text(), "...\n");
    }
}
