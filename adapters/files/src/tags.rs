//! The tags and cover of an encoded track, whichever encoder made it: Vorbis comments and a front cover `PICTURE`
//! in FLAC, an `ilst` in MP4, with Picard's names for what has no standard atom.

use std::io::Cursor;

use anyhow::Result;
use metaflac::block::PictureType;
use mp4ameta::ident::{APPLE_ITUNES_MEAN, FreeformIdentBorrowed};
use mp4ameta::{Data, Img, ImgFmt, Userdata};
use rip_core::Format;

/// `file` with `tags`, Vorbis comments, and the `jpeg` cover.
pub fn tag(
    format: Format,
    file: Vec<u8>,
    tags: &[(String, String)],
    jpeg: Option<Vec<u8>>,
) -> Result<Vec<u8>> {
    match format {
        Format::Flac => flac(file, tags, jpeg),
        Format::Alac => mp4(file, tags, jpeg),
    }
}

fn flac(file: Vec<u8>, tags: &[(String, String)], jpeg: Option<Vec<u8>>) -> Result<Vec<u8>> {
    let mut tag = metaflac::Tag::read_from(&mut Cursor::new(&file))?;
    for (key, value) in tags {
        tag.set_vorbis(key.as_str(), vec![value.as_str()]);
    }
    if let Some(jpeg) = jpeg {
        tag.add_picture("image/jpeg", PictureType::CoverFront, jpeg);
    }
    let mut tagged = Vec::new();
    tag.write_to(&mut tagged)?;
    tagged.extend(metaflac::Tag::skip_metadata(&mut Cursor::new(&file)));
    Ok(tagged)
}

fn mp4(file: Vec<u8>, tags: &[(String, String)], jpeg: Option<Vec<u8>>) -> Result<Vec<u8>> {
    let mut atoms = Userdata::default();
    for (key, value) in tags {
        match key.as_str() {
            "TITLE" => atoms.set_title(value),
            "ARTIST" => atoms.set_artist(value),
            "ALBUMARTIST" => atoms.set_album_artist(value),
            "ALBUM" => atoms.set_album(value),
            "DATE" => atoms.set_year(value),
            "TRACKNUMBER" => atoms.set_track_number(value.parse()?),
            "TRACKTOTAL" => atoms.set_total_tracks(value.parse()?),
            "DISCNUMBER" => atoms.set_disc_number(value.parse()?),
            "DISCTOTAL" => atoms.set_total_discs(value.parse()?),
            "BPM" => atoms.set_bpm(value.parse()?),
            "COPYRIGHT" => atoms.set_copyright(value),
            key => {
                let name = match key {
                    "MUSICBRAINZ_ALBUMID" => "MusicBrainz Album Id".to_string(),
                    "MUSICBRAINZ_TRACKID" => "MusicBrainz Track Id".to_string(),
                    "RELEASECOUNTRY" => "MusicBrainz Album Release Country".to_string(),
                    "INITIALKEY" => "initialkey".to_string(),
                    key if key.starts_with("REPLAYGAIN_") => key.to_lowercase(),
                    key => key.to_string(),
                };
                atoms.set_data(
                    FreeformIdentBorrowed::new_borrowed(APPLE_ITUNES_MEAN, &name),
                    Data::Utf8(value.clone()),
                );
            }
        }
    }
    if let Some(jpeg) = jpeg {
        atoms.set_artwork(Img::new(ImgFmt::Jpeg, jpeg));
    }
    let mut tagged = Cursor::new(file);
    atoms.write_to(&mut tagged)?;
    Ok(tagged.into_inner())
}
