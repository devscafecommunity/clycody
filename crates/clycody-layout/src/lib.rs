//! clycody-layout: binary tiling tree, tabs, docks, mouse hit-testing,
//! keymaps and the command palette model. No terminal I/O.
//!
//! The layout pass ([`frame::compute`]) turns a [`Workspace`] into rectangles
//! and a [`HitMap`]; the renderer and the mouse handler both consume that same
//! result, so clicks always resolve against what was drawn.

pub mod frame;
pub mod geom;
pub mod hit;
pub mod keymap;
pub mod palette;
pub mod tree;
pub mod workspace;

pub use clycody_core::DocId;
pub use frame::{FrameLayout, LayoutConfig, PaneLayout, TabInfo, TabSlot};
pub use geom::Rect;
pub use hit::{HitEntry, HitMap, HitTarget};
pub use keymap::{Action, Chord, Key, Keymap, Mods, Scope};
pub use tree::{Axis, Direction, SplitNodeId, SplitTree};
pub use workspace::{Dock, DockSide, Pane, PaneId, Tab, TabContent, TabId, Workspace};
