//! What Kairos does around a game, never in it: the screen's colours, the ReShade looks, Steam's achievements and trophies.
//! Nothing here runs, loads or allocates until one of its functions is called.
pub mod filters;
pub mod library;
pub mod steam;
pub mod trophies;
mod util;
pub mod vibrance;
