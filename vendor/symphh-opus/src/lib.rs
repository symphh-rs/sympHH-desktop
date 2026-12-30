//! Opus for Symphonia. Symphonia 0.5 reads Ogg Opus files and has no decoder
//! for what is in them; this is one, around the `opus1` crate. A copy of the
//! `symphonia` crate beside this folder puts it on Symphonia's list.

use opus1::multistream::MultistreamDecoder;
use symphonia_core::audio::{AsAudioBufferRef, AudioBuffer, AudioBufferRef, Channels, Signal, SignalSpec};
use symphonia_core::codecs::{
    CODEC_TYPE_OPUS, CodecDescriptor, CodecParameters, Decoder, DecoderOptions, FinalizeResult,
};
use symphonia_core::errors::{Error, Result, unsupported_error};
use symphonia_core::formats::Packet;
use symphonia_core::support_codec;

/// Opus is decoded at this rate whatever the song was recorded at.
const RATE: u32 = 48_000;
/// The longest a packet can be: 120 ms.
const MAX_FRAMES: usize = 5760;

/// What a stream's first packet, `OpusHead`, says (RFC 7845, section 5.1).
#[derive(Debug, PartialEq)]
struct Head {
    channels: usize,
    /// How many frames at the start of the stream are the encoder's lead-in
    /// and not the song.
    pre_skip: u64,
    /// A gain the decoder is to apply, in 256ths of a decibel.
    gain: i16,
    /// The streams the packets hold, and how many of them, the first ones,
    /// are stereo pairs.
    streams: usize,
    coupled: usize,
    /// For each channel, in Opus's order, which decoded channel it is; 255
    /// for silence.
    mapping: [u8; 8],
}

/// Read an `OpusHead`. An `Err` for anything that could not be played with
/// every channel in its place.
fn head(extra_data: &[u8]) -> Result<Head> {
    if extra_data.len() < 19 || !extra_data.starts_with(b"OpusHead") {
        return unsupported_error("opus: no OpusHead");
    }
    let channels = extra_data[9] as usize;
    let pre_skip = u16::from_le_bytes([extra_data[10], extra_data[11]]) as u64;
    let gain = i16::from_le_bytes([extra_data[16], extra_data[17]]);
    let mut mapping = [0u8; 8];
    let (streams, coupled) = match (extra_data[18], channels) {
        // One stream, mono or stereo.
        (0, 1) => (1, 0),
        (0, 2) => {
            mapping[1] = 1;
            (1, 1)
        }
        // Up to eight channels in Vorbis's order, as the table that follows says.
        (1, 1..=8) => {
            let Some(table) = extra_data.get(19..21 + channels) else {
                return unsupported_error("opus: OpusHead is cut short");
            };
            mapping[..channels].copy_from_slice(&table[2..]);
            (table[0] as usize, table[1] as usize)
        }
        _ => return unsupported_error("opus: a channel layout that cannot be placed"),
    };
    let decoded = streams + coupled;
    if streams == 0 || coupled > streams || mapping[..channels].iter().any(|&from| from != 255 && from as usize >= decoded) {
        return unsupported_error("opus: OpusHead's streams do not add up");
    }
    Ok(Head { channels, pre_skip, gain, streams, coupled, mapping })
}

/// Where each channel goes: `places(n)?[i]` is the place, in Symphonia's
/// order, of the channel that is number `i` in Opus's. Opus has Vorbis's
/// order (for 5.1: left, centre, right, back left, back right, LFE);
/// Symphonia's is that of its channel mask, which is also WAV's and FLAC's
/// (left, right, centre, LFE, back left, back right).
fn places(channels: usize) -> Option<&'static [usize]> {
    Some(match channels {
        1 => &[0],
        2 => &[0, 1],
        // left, centre, right
        3 => &[0, 2, 1],
        // front left and right, back left and right
        4 => &[0, 1, 2, 3],
        // left, centre, right, back left, back right
        5 => &[0, 2, 1, 3, 4],
        // ... and LFE
        6 => &[0, 2, 1, 4, 5, 3],
        // left, centre, right, side left, side right, back centre, LFE
        7 => &[0, 2, 1, 5, 6, 4, 3],
        // left, centre, right, side left, side right, back left, back right, LFE
        8 => &[0, 2, 1, 6, 7, 4, 5, 3],
        _ => return None,
    })
}

/// The channels Symphonia's Ogg reader names for a count, for a stream it
/// named none for.
fn mask(channels: usize) -> Option<Channels> {
    let front = Channels::FRONT_LEFT | Channels::FRONT_RIGHT;
    let back = Channels::REAR_LEFT | Channels::REAR_RIGHT;
    let side = Channels::SIDE_LEFT | Channels::SIDE_RIGHT;
    Some(match channels {
        1 => Channels::FRONT_LEFT,
        2 => front,
        3 => front | Channels::FRONT_CENTRE,
        4 => front | back,
        5 => front | Channels::FRONT_CENTRE | back,
        6 => front | Channels::FRONT_CENTRE | Channels::LFE1 | back,
        7 => front | Channels::FRONT_CENTRE | Channels::LFE1 | Channels::REAR_CENTRE | side,
        8 => front | Channels::FRONT_CENTRE | Channels::LFE1 | back | side,
        _ => return None,
    })
}

/// Whether the stream is plain mono or stereo, which one decoder gives as it
/// is. Anything else goes by the head's table, through the decoder for
/// several streams: more channels, a channel left silent, left and right
/// changed about, both taken from one.
fn one_decoder(head: &Head) -> bool {
    let plain: &[u8] = if head.channels == 1 { &[0] } else { &[0, 1] };
    head.streams == 1 && head.channels <= 2 && head.coupled == head.channels - 1 && head.mapping[..head.channels] == *plain
}

/// How many frames to cut from the start and from the end of a packet of
/// `frames` that begins `at` this place in the stream, so that the song alone
/// is left. The stream begins at `start`; its first `pre_skip` frames are the
/// encoder's lead-in; and `length`, when known, is how many frames it has
/// from `start` to where the song ends, the lead-in among them. Places are
/// counted as Symphonia counts a packet's time. Where the length is not
/// known, `marked_end` is what Symphonia marked on the packet to be cut from
/// its end.
fn cuts(at: u64, frames: usize, pre_skip: u64, start: u64, length: Option<u64>, marked_end: usize) -> (usize, usize) {
    let from_start = (start + pre_skip).saturating_sub(at).min(frames as u64) as usize;
    let from_end = match length {
        Some(length) => (at + frames as u64).saturating_sub(start + length).min(frames as u64) as usize,
        None => marked_end,
    };
    (from_start, from_end.min(frames - from_start))
}

enum Inner {
    One(Box<opus1::OpusDecoder>),
    Many(Box<MultistreamDecoder>),
}

/// An Opus decoder for Symphonia.
///
/// It gives the song alone: the encoder's lead-in at the start of the stream
/// (the pre-skip) and what pads its last packet are cut off, so that one song
/// runs into the next with no gap.
pub struct OpusDecoder {
    params: CodecParameters,
    head: Head,
    inner: Inner,
    /// The place in the stream of the packet that comes next, in frames from
    /// the first one decoded. `None` until a packet says where it is: at the
    /// start, and after a seek.
    at: Option<u64>,
    /// One packet as the decoder gives it: the channels turn by turn, in
    /// Opus's order.
    decoded: Vec<f32>,
    /// The same with each channel on its own and in Symphonia's place.
    buf: AudioBuffer<f32>,
}

impl Decoder for OpusDecoder {
    fn try_new(params: &CodecParameters, _options: &DecoderOptions) -> Result<Self> {
        // Symphonia's Ogg reader hands over the stream's whole first packet.
        let Some(extra_data) = params.extra_data.as_deref() else {
            return unsupported_error("opus: no OpusHead");
        };
        let head = head(extra_data)?;
        let failed = |_| Error::Unsupported("opus: the decoder could not be made");
        let rate = opus1::SampleRate::Hz48000;
        let mut inner = if one_decoder(&head) {
            let channels = if head.channels == 1 { opus1::Channels::Mono } else { opus1::Channels::Stereo };
            Inner::One(Box::new(opus1::OpusDecoder::new(rate, channels).map_err(failed)?))
        } else {
            let mapping = &head.mapping[..head.channels];
            Inner::Many(Box::new(
                MultistreamDecoder::new(rate, head.channels, head.streams, head.coupled, mapping).map_err(failed)?,
            ))
        };
        match &mut inner {
            Inner::One(decoder) => decoder.set_gain(head.gain),
            Inner::Many(decoder) => decoder.set_gain(head.gain),
        }
        // The reader's word on which channels these are, when it has one for
        // as many as the head counts.
        let named = params.channels.filter(|named| named.count() == head.channels);
        let Some(channels) = named.or_else(|| mask(head.channels)) else {
            return unsupported_error("opus: a channel layout that cannot be placed");
        };
        Ok(Self {
            params: params.clone(),
            decoded: vec![0.; MAX_FRAMES * head.channels],
            buf: AudioBuffer::new(MAX_FRAMES as u64, SignalSpec::new(RATE, channels)),
            head,
            inner,
            at: None,
        })
    }

    fn supported_codecs() -> &'static [CodecDescriptor] {
        &[support_codec!(CODEC_TYPE_OPUS, "opus", "Opus")]
    }

    fn reset(&mut self) {
        match &mut self.inner {
            Inner::One(decoder) => decoder.reset_state(),
            Inner::Many(decoder) => decoder.reset_state(),
        }
        // The next packet says where it is.
        self.at = None;
    }

    fn codec_params(&self) -> &CodecParameters {
        &self.params
    }

    fn decode(&mut self, packet: &Packet) -> Result<AudioBufferRef<'_>> {
        self.buf.clear();
        // The packet's place in the stream. Only the first packet, and the
        // first after a seek, is asked for it; from there the frames are
        // counted. Symphonia's times are not the stream's in a file so short
        // that all its sound is on one Ogg page: there it takes the padding
        // after the song for a delay before it, and moves every time but the
        // first back by that much.
        let at = self.at.unwrap_or_else(|| packet.ts());
        let decoded = match &mut self.inner {
            Inner::One(decoder) => decoder.decode(&packet.data, MAX_FRAMES, &mut self.decoded),
            Inner::Many(decoder) => decoder.decode(&packet.data, MAX_FRAMES, &mut self.decoded),
        };
        // A packet that cannot be decoded is passed over by the player.
        let Ok(frames) = decoded else {
            self.at = Some(at + packet.dur());
            return Err(Error::DecodeError("opus: a packet could not be decoded"));
        };
        let frames = frames.min(MAX_FRAMES);
        self.at = Some(at + frames as u64);
        let channels = self.head.channels;
        self.buf.render_reserved(Some(frames));
        for (from, &to) in places(channels).unwrap_or(&[]).iter().enumerate() {
            let out = self.buf.chan_mut(to);
            for (frame, sample) in out.iter_mut().enumerate() {
                *sample = self.decoded[frame * channels + from];
            }
        }
        // The song is what lies from the pre-skip up to the stream's last
        // frame. Symphonia never marks the pre-skip on a packet for Opus, and
        // marks the padding of the last packet only in some files, so both
        // ends are worked out here. Its mark for the end is taken where the
        // stream's length is not known.
        let (start, end) =
            cuts(at, frames, self.head.pre_skip, self.params.start_ts, self.params.n_frames, packet.trim_end() as usize);
        self.buf.trim(start, end);
        Ok(self.buf.as_audio_buffer_ref())
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> AudioBufferRef<'_> {
        self.buf.as_audio_buffer_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An `OpusHead` as an Ogg Opus stream begins with one.
    fn opus_head(channels: u8, pre_skip: u16, gain: i16, family: u8, rest: &[u8]) -> Vec<u8> {
        let mut bytes = b"OpusHead\x01".to_vec();
        bytes.push(channels);
        bytes.extend(pre_skip.to_le_bytes());
        bytes.extend(48_000u32.to_le_bytes());
        bytes.extend(gain.to_le_bytes());
        bytes.push(family);
        bytes.extend(rest);
        bytes
    }

    #[test]
    fn reads_a_stereo_head() {
        let stereo = head(&opus_head(2, 312, 0, 0, &[])).unwrap();
        assert_eq!(stereo, Head { channels: 2, pre_skip: 312, gain: 0, streams: 1, coupled: 1, mapping: [0, 1, 0, 0, 0, 0, 0, 0] });
        let mono = head(&opus_head(1, 3840, -256, 0, &[])).unwrap();
        assert_eq!(mono, Head { channels: 1, pre_skip: 3840, gain: -256, streams: 1, coupled: 0, mapping: [0; 8] });
    }

    #[test]
    fn reads_a_surround_head() {
        let surround = head(&opus_head(6, 312, 0, 1, &[4, 2, 0, 4, 1, 2, 3, 5])).unwrap();
        assert_eq!(surround, Head { channels: 6, pre_skip: 312, gain: 0, streams: 4, coupled: 2, mapping: [0, 4, 1, 2, 3, 5, 0, 0] });
        // A silent channel is marked 255.
        assert!(head(&opus_head(3, 0, 0, 1, &[1, 1, 0, 255, 1])).is_ok());
    }

    #[test]
    fn refuses_what_it_cannot_place() {
        let refused: [(&str, Vec<u8>); 10] = [
            ("no head", Vec::new()),
            ("another codec's head", b"\x01vorbis and nineteen bytes".to_vec()),
            ("a head cut short", opus_head(2, 312, 0, 0, &[])[..18].to_vec()),
            ("no channels", opus_head(0, 312, 0, 0, &[])),
            ("three channels with no word on where they go", opus_head(3, 312, 0, 0, &[])),
            ("nine channels", opus_head(9, 312, 0, 1, &[5, 4, 0, 1, 2, 3, 4, 5, 6, 7, 8])),
            ("a layout of someone's own", opus_head(2, 312, 0, 255, &[1, 1, 0, 1])),
            ("a surround head cut short", opus_head(6, 312, 0, 1, &[4, 2, 0, 4, 1])),
            ("more pairs than streams", opus_head(2, 312, 0, 1, &[1, 2, 0, 1])),
            ("a channel from a stream that is not there", opus_head(6, 312, 0, 1, &[4, 2, 0, 4, 1, 2, 3, 6])),
        ];
        for (what, bytes) in refused {
            assert!(head(&bytes).is_err(), "{what}");
        }
    }

    #[test]
    fn cuts_the_lead_in_and_the_padding_and_nothing_else() {
        // A stream from 0 with a pre-skip of 312 and 48,312 frames in all: packets of 960.
        let stream = |at: u64, marked: usize| cuts(at, 960, 312, 0, Some(48_312), marked);
        assert_eq!(stream(0, 0), (312, 0), "the first packet loses the lead-in");
        assert_eq!(stream(960, 0), (0, 0));
        assert_eq!(stream(47_040, 0), (0, 0));
        assert_eq!(stream(48_000, 0), (0, 648), "the last packet loses what is past the end");
        assert_eq!(stream(48_000, 648), (0, 648), "also where Symphonia marked it: it is cut once");
        assert_eq!(stream(48_960, 0), (0, 960), "a packet wholly past the end gives nothing");
        // A lead-in longer than a packet takes all of the first and some of the next.
        assert_eq!(cuts(0, 960, 1_000, 0, Some(48_000), 0), (960, 0));
        assert_eq!(cuts(960, 960, 1_000, 0, Some(48_000), 0), (40, 0));
        // A stream that does not begin at 0 (cut from a broadcast): its length counts from where it begins.
        let late = |at: u64| cuts(at, 960, 312, 1_000_000, Some(48_312), 0);
        assert_eq!(late(1_000_000), (312, 0));
        assert_eq!(late(1_000_960), (0, 0), "a song that does not start at 0 is not taken to be over");
        assert_eq!(late(1_048_000), (0, 648));
        // Where the length is not known, Symphonia's mark for the end is all there is.
        assert_eq!(cuts(48_000, 960, 312, 0, None, 648), (0, 648));
        assert_eq!(cuts(48_000, 960, 312, 0, None, 0), (0, 0));
        // Never more than there is.
        assert_eq!(cuts(0, 100, 312, 0, Some(50), 0), (100, 0));
    }

    #[test]
    fn one_decoder_is_for_plain_mono_and_stereo_only() {
        assert!(one_decoder(&head(&opus_head(1, 312, 0, 0, &[])).unwrap()));
        assert!(one_decoder(&head(&opus_head(2, 312, 0, 0, &[])).unwrap()));
        // The same two said the long way round.
        assert!(one_decoder(&head(&opus_head(1, 312, 0, 1, &[1, 0, 0])).unwrap()));
        assert!(one_decoder(&head(&opus_head(2, 312, 0, 1, &[1, 1, 0, 1])).unwrap()));
        // One stream all the same, but not left and right as they come: these go by the table.
        let swapped = head(&opus_head(2, 312, 0, 1, &[1, 1, 1, 0])).unwrap();
        let both_from_one = head(&opus_head(2, 312, 0, 1, &[1, 0, 0, 0])).unwrap();
        let three_from_a_pair = head(&opus_head(3, 312, 0, 1, &[1, 1, 0, 1, 0])).unwrap();
        let one_silent = head(&opus_head(2, 312, 0, 1, &[1, 1, 0, 255])).unwrap();
        for odd in [&swapped, &both_from_one, &three_from_a_pair, &one_silent] {
            assert!(!one_decoder(odd), "{odd:?}");
        }
        assert!(!one_decoder(&head(&opus_head(6, 312, 0, 1, &[4, 2, 0, 4, 1, 2, 3, 5])).unwrap()));
    }

    #[test]
    fn puts_vorbis_order_into_symphonias() {
        assert_eq!(places(1), Some(&[0][..]));
        assert_eq!(places(2), Some(&[0, 1][..]));
        // Opus: left, centre, right, back left, back right, LFE.
        // Symphonia: left, right, centre, LFE, back left, back right.
        assert_eq!(places(6), Some(&[0, 2, 1, 4, 5, 3][..]));
        for channels in 1..=8 {
            let mut seen = places(channels).unwrap().to_vec();
            seen.sort();
            assert_eq!(seen, (0..channels).collect::<Vec<_>>(), "{channels} channels each have a place of their own");
        }
        assert_eq!((places(0), places(9)), (None, None));
    }
}
