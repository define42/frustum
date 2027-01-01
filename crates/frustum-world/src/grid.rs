//! Grid dimensions shared by the world generator and the renderer.

/// Width and depth of one chunk in plots.
pub const PLOTS: i32 = 8;
/// Studs along an edge of a plot and a chunk respectively.
pub const PLOT_STUDS: i32 = 8;
pub const STUDS: i32 = PLOTS * PLOT_STUDS;
/// Radius in studs of the walking brick scene.
pub const LOCAL_REACH: i32 = 6 * STUDS;
/// Width in chunks of one independently streamed brick page.
pub const PAGE_CHUNKS: i32 = 4;

/// Upper bound for the compact support renderer. Taller land uses sparse faces.
pub const COMPACT_ELEVATION: i32 = 240;
