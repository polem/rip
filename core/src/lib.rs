//! Ripping vinyl: a record's sides are recorded, split into tracks at their silences, and exported tagged.

pub mod album;
pub mod levels;
pub mod ports;
pub mod ripper;
pub mod split;

pub use album::{Album, Export, Exported, Side, Track};
pub use levels::Level;
pub use ripper::{Ripper, Status};
