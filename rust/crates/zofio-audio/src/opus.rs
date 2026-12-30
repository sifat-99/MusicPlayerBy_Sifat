//! Connects an Opus decoder to Symphonia, which reads Opus files but cannot decode them.

use std::sync::LazyLock;

use ropus::DecodeMode;
use symphonia::core::audio::{
    AsGenericAudioBufferRef, Audio, AudioBuffer, AudioMut, AudioSpec, Channels,
    GenericAudioBufferRef,
};
use symphonia::core::codecs::CodecInfo;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder, AudioDecoderOptions, FinalizeResult,
};
use symphonia::core::codecs::registry::{
    CodecRegistry, RegisterableAudioDecoder, SupportedAudioCodec,
};
use symphonia::core::errors::{Result, decode_error, unsupported_error};
use symphonia::core::packet::PacketRef;

/// Opus always works at this rate, whatever was recorded.
const RATE: u32 = 48_000;

/// Symphonia's decoders, and this one.
pub fn codecs() -> &'static CodecRegistry {
    static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder::<Decoder>();
        codecs
    });
    &CODECS
}

struct Decoder {
    parameters: AudioCodecParameters,
    opus: ropus::Decoder,
    samples: Vec<f32>,
    decoded: AudioBuffer<f32>,
}

impl Decoder {
    fn new(parameters: &AudioCodecParameters) -> Result<Self> {
        let Some(channels) = parameters.channels.clone() else {
            return unsupported_error("opus: unknown number of channels");
        };
        let opus = start(parameters)?;
        let longest = opus.max_frame_samples_per_channel();
        Ok(Self {
            parameters: parameters.clone(),
            opus,
            samples: vec![0.0; longest * channels.count()],
            decoded: AudioBuffer::new(AudioSpec::new(RATE, channels), longest),
        })
    }
}

fn start(parameters: &AudioCodecParameters) -> Result<ropus::Decoder> {
    let channels = match parameters.channels.as_ref().map(Channels::count) {
        Some(1) => ropus::Channels::Mono,
        Some(2) => ropus::Channels::Stereo,
        _ => return unsupported_error("opus: only mono and stereo are supported"),
    };
    let Ok(mut opus) = ropus::Decoder::new(RATE, channels) else {
        return unsupported_error("opus: the decoder did not start");
    };
    let gain = parameters.extra_data.as_deref().map_or(0, gain);
    if opus.set_gain(gain).is_err() {
        return unsupported_error("opus: impossible volume");
    }
    Ok(opus)
}

/// The volume change that the header of an Ogg file asks for.
fn gain(header: &[u8]) -> i32 {
    let bytes = header
        .strip_prefix(b"OpusHead")
        .and_then(|header| header.get(8..10)?.try_into().ok());
    bytes.map_or(0, |bytes| i32::from(i16::from_le_bytes(bytes)))
}

impl AudioDecoder for Decoder {
    fn codec_info(&self) -> &CodecInfo {
        &Self::supported_codecs()[0].info
    }

    fn codec_params(&self) -> &AudioCodecParameters {
        &self.parameters
    }

    fn reset(&mut self) {
        // The same settings worked before, so this does not fail.
        if let Ok(opus) = start(&self.parameters) {
            self.opus = opus;
        }
    }

    fn decode_ref(&mut self, packet: &PacketRef<'_>) -> Result<GenericAudioBufferRef<'_>> {
        self.decoded.clear();
        // The decoder takes an empty packet for a lost one, and would make up sound for it.
        if packet.data.is_empty() {
            return decode_error("opus: empty packet");
        }
        let Ok(frames) = self
            .opus
            .decode_float(packet.data, &mut self.samples, DecodeMode::Normal)
        else {
            return decode_error("opus: damaged packet");
        };
        let samples = &self.samples[..frames * self.decoded.spec().channels().count()];
        self.decoded.render_uninit(Some(frames));
        self.decoded.copy_from_slice_interleaved(&samples);
        self.decoded.trim(
            packet.trim_start.get() as usize,
            packet.trim_end.get() as usize,
        );
        Ok(self.decoded.as_generic_audio_buffer_ref())
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> GenericAudioBufferRef<'_> {
        self.decoded.as_generic_audio_buffer_ref()
    }
}

impl RegisterableAudioDecoder for Decoder {
    fn try_registry_new(
        parameters: &AudioCodecParameters,
        _: &AudioDecoderOptions,
    ) -> Result<Box<dyn AudioDecoder>> {
        Ok(Box::new(Self::new(parameters)?))
    }

    fn supported_codecs() -> &'static [SupportedAudioCodec] {
        const OPUS: SupportedAudioCodec = SupportedAudioCodec {
            id: CODEC_ID_OPUS,
            info: CodecInfo {
                short_name: "opus",
                long_name: "Opus",
                profiles: &[],
            },
        };
        &[OPUS]
    }
}
