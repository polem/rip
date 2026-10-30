//! Ripping vinyl: a record's sides are recorded, split into tracks at their silences, and exported tagged.

pub mod album;
pub mod contributions;
pub mod inputs;
pub mod levels;
pub mod locked_groove;
pub mod photo;
pub mod player;
pub mod ports;
pub mod release;
pub mod ripper;
pub mod sound;
pub mod speed;
pub mod split;

pub use album::{Album, Export, Exported, Field, Format, Side, Track};
pub use levels::Level;
pub use photo::{Line, Photo, Reading};
pub use player::Playhead;
pub use release::{Candidate, Criteria, Release, ReleaseTrack, Source};
pub use ripper::{Analysis, Ripper, Status};
pub use sound::{Colour, Sound};
pub use speed::SpeedCheck;
