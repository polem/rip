//! Ripping vinyl: a record's sides are recorded, split into tracks at their silences, and exported tagged.

pub mod album;
pub mod contributions;
pub mod inputs;
pub mod levels;
pub mod locked_groove;
pub mod loudness;
pub mod names;
pub mod outline;
pub mod photo;
pub mod player;
pub mod ports;
pub mod pressing;
pub mod release;
pub mod ripper;
pub mod sound;
pub mod speed;
pub mod split;
mod threads;

pub use album::{
    Album, BeatGrid, Export, ExportState, Exported, Field, Format, LastExport, Side, SnapMode,
    Track,
};
pub use levels::Level;
pub use photo::{Line, Photo, PhotoKind, Reading};
pub use player::{Playhead, TrackWav};
pub use release::{Candidate, Criteria, Release, ReleaseTrack, Source, not_ripped};
pub use ripper::{Analysis, ExportProgress, LevelAdvice, Ripper, Second, Status, StopReason};
pub use sound::{Colour, Sound};
pub use speed::SpeedCheck;
