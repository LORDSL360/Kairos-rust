//! Game filters: our ReShade copy beside a game's program, its looks and what the page shows of them.
//! `look` says what each look is, `game` what a program is and whether it may get one, `place` puts the files in and out.
pub mod game;
pub mod look;
pub mod picture;
pub mod place;
pub mod preview;

pub use game::{Api, Guard, Program, guard, is_online};
pub use look::{Look, Tab, Values};
pub use place::{Refused, State, add, confirm, install, is_running, remove, remove_all, repair, set_key, set_look, state, take_off};
