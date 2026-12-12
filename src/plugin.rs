//! The VST3 (and CLAP) wrapper. Stereo in, stereo out, audio untouched, no
//! latency reported: the plug-in never delays the DAW path.

use std::num::NonZeroU32;
use std::sync::Arc;

use nih_plug::prelude::*;

use crate::engine::Engine;

pub struct PhoneCheck {
    params: Arc<PhoneCheckParams>,
    engine: Engine,
}

#[derive(Params)]
pub struct PhoneCheckParams {
    /// raw pcm on the lan (default) or opus for weak wifi
    #[id = "lossless"]
    pub lossless: BoolParam,
}

impl Default for PhoneCheckParams {
    fn default() -> Self {
        Self {
            lossless: BoolParam::new("Lossless pcm", true),
        }
    }
}

impl Default for PhoneCheck {
    fn default() -> Self {
        Self {
            params: Arc::new(PhoneCheckParams::default()),
            engine: Engine::new(),
        }
    }
}

impl Plugin for PhoneCheck {
    const NAME: &'static str = "saintphonecheck";
    const VENDOR: &'static str = "saint";
    const URL: &'static str = "https://github.com/renderdrx-cmd/saintphonecheck";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: NonZeroU32::new(2),
        main_output_channels: NonZeroU32::new(2),
        aux_input_ports: &[],
        aux_output_ports: &[],
        names: PortNames::const_default(),
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::None;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::None;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.engine.set_sample_rate(buffer_config.sample_rate);
        true
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        // the local server starts here, the first time the window opens
        self.engine.editor()
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.engine.set_lossless(self.params.lossless.value());
        let channels = buffer.as_slice();
        if channels.len() >= 2 {
            self.engine.push(channels[0], channels[1]);
        }
        // the input is already in the output buffer: nothing is written here
        ProcessStatus::Normal
    }
}

impl ClapPlugin for PhoneCheck {
    const CLAP_ID: &'static str = "site.saint.saintphonecheck";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("listen to the mix on a phone in the same wifi");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] =
        &[ClapFeature::AudioEffect, ClapFeature::Stereo];
}

impl Vst3Plugin for PhoneCheck {
    const VST3_CLASS_ID: [u8; 16] = *b"saintphonecheck1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Tools];
}

nih_export_vst3!(PhoneCheck);
