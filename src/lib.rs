//! # a.engine
//!
//! An engine for ASCII games and art. Everything is a grid of cells
//! (glyph + foreground + background); you draw into the grid, and a backend
//! shows it in a GPU window or a terminal.
//!
//! ```no_run
//! use aengine::prelude::*;
//!
//! struct Hello;
//! impl Game for Hello {
//!     fn update(&mut self, ctx: &mut Ctx) {
//!         if ctx.pressed(Key::Escape) { ctx.quit(); }
//!     }
//!     fn draw(&mut self, _ctx: &Ctx, s: &mut Grid) {
//!         s.frame(s.rect(), BoxStyle::Rounded, Rgba::CYAN, Rgba::TRANSPARENT);
//!         s.print_markup(pt(2, 1), "hello [#f80]ASCII[/] world", Rgba::WHITE, Rgba::TRANSPARENT);
//!     }
//! }
//! aengine::run(Config::default(), Hello).unwrap();
//! ```

pub use ae_ai as ai;
pub use ae_app as app;
pub use ae_asset as asset;
/// The path of a file under the game's `assets` folder, in development
/// and when packaged (see [`ae_asset::paths`]).
pub use ae_asset::asset_path;
pub use ae_audio as audio;
pub use ae_core as core;
pub use ae_font as font;
pub use ae_fx as fx;
pub use ae_game as game;
pub use ae_gpu3d as gpu3d;
pub use ae_io as io;
pub use ae_nav as nav;
pub use ae_physics as physics;
pub use ae_profile as profile;
pub use ae_raster as raster;
pub use ae_render as render;
pub use ae_rogue as rogue;
pub use ae_script as script;
pub use ae_story as story;
pub use ae_ui as ui;
pub use ae_world as world;

pub use ae_app::{BackendKind, Config, Ctx, FontSpec, Game, PostFx, run, run_with};

/// Everything a typical game needs.
pub mod prelude {
    pub use ae_app::{BackendKind, Binding, Config, Ctx, FontSpec, Game, InputMap, PostFx};
    pub use ae_core::boxdraw::BoxStyle;
    pub use ae_core::geom::line;
    pub use ae_core::{
        Array2D, Blend, Camera2D, Cell, CellFlags, Event, Grid, Key, KeyEvent, KeyState, Layers, MessageLog, Mods,
        MouseButton, MouseEvent, MouseKind, PadAxis, PadButton, PadEvent, Point, Rect, Rgba, Rng, pt, rgb,
    };
}
