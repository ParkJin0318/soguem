use std::ptr::NonNull;
use std::sync::{Arc, Mutex, Weak};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained, DispatchTime};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_avf_audio::{AVAudioEngine, AVAudioEngineConfigurationChangeNotification, AVAudioFile, AVAudioFormat, AVAudioPCMBuffer, AVAudioTime};
use objc2_core_audio::AudioObjectPropertyAddress;
use objc2_foundation::{NSNotification, NSNotificationCenter, NSURL};

use super::buffers::{buffer_level, open_track};
use super::mic_tap::MicTapState;
use super::objects::{DEFAULT_INPUT, Listener, SYSTEM, listen, unlisten};
use super::paths::{create_directory, file_url, path_of, remove};
use super::system_tap::SystemAudioTap;
use super::{Shared, locked, volume};
use crate::events::complain;
use crate::failure::Failure;
use crate::levels::{LevelReceiver, level_stream};
use crate::restart::{INTERVAL, Restarts, gave_up_message, next_attempt};
use crate::track::{mic_start_offset, mic_track, system_track};

const TAP_FRAMES: u32 = 4096;
const DETACHED_ENGINE_LIFETIME: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedAudio {
    pub system: Option<String>,
    pub mic: Option<String>,
    pub mic_start_offset: f64,
}

#[derive(Default)]
struct MicSide {
    restarts: Restarts,
    engine: Option<Retained<AVAudioEngine>>,
    observer: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    input_listener: Option<Listener>,
}

#[derive(Default)]
struct Current {
    system: Option<Retained<NSURL>>,
    mic: Option<Retained<NSURL>>,
    previous_volume: Option<f32>,
}

pub struct MeetingRecorder {
    directory: Shared<Retained<NSURL>>,
    boosts_input_volume: bool,
    on_mic_gave_up: Box<dyn Fn() + Send + Sync>,
    mic_tap: Arc<MicTapState>,
    system_tap: SystemAudioTap,
    mic_queue: DispatchRetained<DispatchQueue>,
    listener_queue: DispatchRetained<DispatchQueue>,
    mic_side: Mutex<Shared<MicSide>>,
    current: Mutex<Shared<Current>>,
}

impl MeetingRecorder {
    pub fn new(directory: &str, tap_name: &str, boosts_input_volume: bool, on_mic_gave_up: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            directory: Shared(file_url(directory)),
            boosts_input_volume,
            on_mic_gave_up: Box::new(on_mic_gave_up),
            mic_tap: Arc::new(MicTapState::new()),
            system_tap: SystemAudioTap::new(tap_name),
            mic_queue: DispatchQueue::new("meeting.mic-engine", None),
            listener_queue: DispatchQueue::new("meeting.default-input", None),
            mic_side: Mutex::new(Shared(MicSide::default())),
            current: Mutex::new(Shared(Current::default())),
        })
    }

    pub fn start(self: &Arc<Self>, meeting_id: &str) -> Result<(), Failure> {
        autoreleasepool(|_| {
            create_directory(&self.directory)?;
            let system = self.system_tap.start(&system_track(meeting_id), &self.directory)?;
            locked(&self.current).0.system = Some(system);
            if self.boosts_input_volume {
                locked(&self.current).0.previous_volume = volume::raise();
            }
            self.start_mic(meeting_id).inspect_err(|_| {
                self.system_tap.stop();
                self.mic_tap.close();
                self.restore_input_volume();
                locked(&self.current).0.system = None;
            })
        })
    }

    fn start_mic(self: &Arc<Self>, meeting_id: &str) -> Result<(), Failure> {
        let engine = unsafe { AVAudioEngine::new() };
        let format = unsafe { engine.inputNode().outputFormatForBus(0) };
        let (url, file) = open_mic_file(&self.directory, meeting_id, &format)?;
        self.mic_tap.open(Some(file));
        let engine = Shared(engine);
        let mut started = Ok(());
        self.mic_queue.exec_sync(|| {
            let side = &mut locked(&self.mic_side).0;
            side.restarts.resume();
            started = self.start_engine(side, engine.into_inner());
            if started.is_ok() {
                self.install_input_listener(side);
            }
        });
        started?;
        locked(&self.current).0.mic = Some(url);
        Ok(())
    }

    fn start_engine(self: &Arc<Self>, side: &mut MicSide, engine: Retained<AVAudioEngine>) -> Result<(), Failure> {
        let mic_tap = Arc::clone(&self.mic_tap);
        let receive = RcBlock::new(move |buffer: NonNull<AVAudioPCMBuffer>, at: NonNull<AVAudioTime>| {
            let (buffer, at) = unsafe { (buffer.as_ref(), at.as_ref()) };
            mic_tap.receive(Some(buffer), Some(at), || buffer_level(buffer));
        });
        unsafe {
            let input = engine.inputNode();
            let format = input.outputFormatForBus(0);
            input.installTapOnBus_bufferSize_format_block(0, TAP_FRAMES, Some(&format), RcBlock::as_ptr(&receive));
            if let Err(error) = engine.startAndReturnError() {
                input.removeTapOnBus(0);
                return Err(error.into());
            }
        }
        side.observer = Some(self.observe_configuration(&engine));
        side.engine = Some(engine);
        Ok(())
    }

    fn observe_configuration(self: &Arc<Self>, engine: &Retained<AVAudioEngine>) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
        let recorder = Arc::downgrade(self);
        let stalled = Retained::as_ptr(engine) as usize;
        let changed = RcBlock::new(move |_: NonNull<NSNotification>| {
            on_mic_queue(&recorder, move |recorder| recorder.restart_engine(stalled));
        });
        unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(AVAudioEngineConfigurationChangeNotification),
                Some(engine),
                None,
                &changed,
            )
        }
    }

    fn restart_engine(self: &Arc<Self>, stalled: usize) {
        let side = &mut locked(&self.mic_side).0;
        let is_current = side.engine.as_ref().is_some_and(|engine| Retained::as_ptr(engine) as usize == stalled);
        if side.restarts.is_stopped() || !is_current {
            return;
        }
        self.detach_engine(side);
        self.replace_engine(side);
    }

    fn replace_engine(self: &Arc<Self>, side: &mut MicSide) {
        let generation = side.restarts.begin();
        self.try_replacement(side, generation, 0);
    }

    fn try_replacement(self: &Arc<Self>, side: &mut MicSide, generation: u64, attempt: u32) {
        if !side.restarts.is_current(generation) {
            return;
        }
        let engine = unsafe { AVAudioEngine::new() };
        let mut failure = None;
        if unsafe { engine.inputNode().outputFormatForBus(0).sampleRate() } > 0.0 {
            match self.start_engine(side, engine) {
                Ok(()) => return,
                Err(error) => failure = Some(error.to_string()),
            }
        }
        let Some(next) = next_attempt(attempt) else {
            complain(&gave_up_message(failure.as_deref()));
            (self.on_mic_gave_up)();
            return;
        };
        let recorder = Arc::clone(self);
        self.after(INTERVAL, move || {
            let side = &mut locked(&recorder.mic_side).0;
            recorder.try_replacement(side, generation, next);
        });
    }

    fn after(&self, delay: std::time::Duration, work: impl FnOnce() + Send + 'static) {
        let when = DispatchTime::try_from(delay).unwrap_or(DispatchTime::NOW);
        let _ = self.mic_queue.after(when, move || autoreleasepool(|_| work()));
    }

    pub fn retry_mic(self: &Arc<Self>) {
        on_mic_queue(&Arc::downgrade(self), |recorder| {
            let side = &mut locked(&recorder.mic_side).0;
            if side.restarts.is_stopped() {
                return;
            }
            if side.engine.is_some() {
                recorder.detach_engine(side);
            }
            recorder.replace_engine(side);
        });
    }

    fn default_input_changed(self: &Arc<Self>) {
        let side = &mut locked(&self.mic_side).0;
        if !side.restarts.is_stopped() && side.engine.is_none() {
            self.replace_engine(side);
        }
    }

    fn install_input_listener(self: &Arc<Self>, side: &mut MicSide) {
        if side.input_listener.is_some() {
            return;
        }
        let recorder = Arc::downgrade(self);
        let listener: Listener = RcBlock::new(move |_: u32, _: NonNull<AudioObjectPropertyAddress>| {
            on_mic_queue(&recorder, |recorder| recorder.default_input_changed());
        });
        if listen(SYSTEM, DEFAULT_INPUT, &self.listener_queue, &listener) {
            side.input_listener = Some(listener);
        }
    }

    fn detach_engine(&self, side: &mut MicSide) {
        if let Some(observer) = side.observer.take() {
            unsafe { NSNotificationCenter::defaultCenter().removeObserver((*observer).as_ref()) };
        }
        let Some(engine) = side.engine.take() else { return };
        unsafe {
            engine.inputNode().removeTapOnBus(0);
            engine.stop();
        }
        let engine = Shared(engine);
        self.after(DETACHED_ENGINE_LIFETIME, move || drop(engine.into_inner()));
    }

    pub fn stop(&self) -> RecordedAudio {
        autoreleasepool(|_| {
            self.system_tap.stop();
            self.mic_queue.exec_sync(|| {
                let side = &mut locked(&self.mic_side).0;
                side.restarts.stop();
                if let Some(listener) = side.input_listener.take() {
                    unlisten(SYSTEM, DEFAULT_INPUT, &self.listener_queue, &listener);
                }
                self.detach_engine(side);
            });
            self.mic_tap.close();
            self.restore_input_volume();
            let Current { system, mic, .. } = std::mem::take(&mut locked(&self.current).0);
            let system = system.filter(|url| {
                let received = self.system_tap.did_receive_audio();
                if !received {
                    remove(url);
                }
                received
            });
            RecordedAudio {
                system: system.map(|url| path_of(&url)),
                mic: mic.map(|url| path_of(&url)),
                mic_start_offset: mic_start_offset(self.system_tap.first_buffer_at(), self.mic_tap.first_buffer_at()),
            }
        })
    }

    pub fn set_paused(&self, paused: bool) {
        self.mic_tap.set_paused(paused);
        self.system_tap.set_paused(paused);
    }

    fn restore_input_volume(&self) {
        let previous = locked(&self.current).0.previous_volume.take();
        if let Some(previous) = previous {
            volume::set(previous);
        }
    }

    pub fn mic_levels(&self) -> LevelReceiver {
        let (sender, receiver) = level_stream(Some(1));
        self.mic_tap.subscribe(sender);
        receiver
    }

    pub fn system_level(&self) -> f32 {
        self.system_tap.take_level()
    }
}

fn on_mic_queue(recorder: &Weak<MeetingRecorder>, work: impl FnOnce(&Arc<MeetingRecorder>) + Send + 'static) {
    let Some(recorder) = recorder.upgrade() else { return };
    let queue = recorder.mic_queue.clone();
    queue.exec_async(move || autoreleasepool(|_| work(&recorder)));
}

fn open_mic_file(directory: &NSURL, meeting_id: &str, format: &AVAudioFormat) -> Result<(Retained<NSURL>, Retained<AVAudioFile>), Failure> {
    open_track(directory, &mic_track(meeting_id), format, |file| *unsafe { file.processingFormat() } == *format)
}
