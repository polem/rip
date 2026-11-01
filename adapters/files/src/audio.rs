//! Audio files decoded to stereo, to import as a side: WAV, AIFF, FLAC, ALAC, MP3 and AAC.

use std::io::ErrorKind;

use anyhow::{Context, Result};
use rip_core::inputs::stereo;
use rip_core::ports::Audio;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_AAC, CODEC_TYPE_MP3, CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The file at `path`, as `decode_audio` decodes it.
#[cfg(feature = "disk")]
pub fn open_audio(path: &std::path::Path) -> Result<Audio> {
    let extension = path.extension().and_then(|e| e.to_str());
    decode_audio(Box::new(std::fs::File::open(path)?), extension)
}

/// The audio file `file`, named with `extension`: its first audio track's first two channels, a mono one twice.
pub fn decode_audio(file: Box<dyn MediaSource>, extension: Option<&str>) -> Result<Audio> {
    let mut hint = Hint::new();
    if let Some(extension) = extension {
        hint.with_extension(extension);
    }
    let stream = MediaSourceStream::new(file, Default::default());
    let mut format = (symphonia::default::get_probe())
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .context("not an audio file Rip reads")?
        .format;
    let track = (format.tracks().iter())
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .context("no audio in the file")?;
    let params = &track.codec_params;
    let id = track.id;
    let rate = params
        .sample_rate
        .context("the file tells no sample rate")?;
    let frames = params.n_frames;
    let lossy = [CODEC_TYPE_MP3, CODEC_TYPE_AAC].contains(&params.codec);
    let mut decoder = symphonia::default::get_codecs().make(params, &DecoderOptions::default())?;
    let pcm = std::iter::from_fn(move || {
        loop {
            let packet = match format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return None,
                Err(e) => return Some(Err(e.into())),
            };
            if packet.track_id() != id {
                continue;
            }
            let decoded = match decoder.decode(&packet) {
                Ok(decoded) => decoded,
                // A damaged frame of an MP3 or AAC stream: skipped, as players do.
                Err(Error::DecodeError(_)) => continue,
                Err(e) => return Some(Err(e.into())),
            };
            let channels = decoded.spec().channels.count();
            let mut samples = SampleBuffer::new(decoded.capacity() as u64, *decoded.spec());
            samples.copy_interleaved_ref(decoded);
            let frames = samples.samples().chunks(channels);
            return Some(Ok(frames.map(|frame| stereo(frame, 0)).collect()));
        }
    });
    Ok(Audio {
        rate,
        frames,
        lossy,
        pcm: Box::new(pcm),
    })
}
