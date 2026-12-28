//! Plays the game's sound commands.
//!
//! [`law`] is the original's way from a place to loudness, exact and proven. This file keeps the voices and hands the numbers
//! to one of two mixers: [`original`], the original's own loop, or the shared mixer with smooth resampling at the device's
//! rate. Nothing in here knows about banks or files: sounds arrive decoded.

pub mod law;
pub mod original;
mod rate;
mod speech;

use duck_seam::Sound;
use duck_settings::Settings;
use original::{Table, Tune, SLOTS};
use osp_engine::voice::{Fixed, Listener, SoundId, VoiceCommand, VoiceId, VoiceParams, VoiceReport};
use speech::Recorded;
use retro_audio::{Channels, Engine, EngineConfig, Mixer, PanLaw, PlayOptions, SoundBuffer, StreamSource, Volume};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

pub use retro_audio;

/// Frames mixed ahead of the device. With the original's loop everything is, so this is also its delay (93 ms; the original
/// itself keeps up to 250 ms ready). In the shared mixer only music is, and what the game queues must arrive this long before
/// a part ends.
const READ_AHEAD: usize = 2048;

/// Something in the command stream that cannot be right. The rest is still carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    UnknownSound(SoundId),
    /// All voices are taken.
    NoFreeVoice(VoiceId),
    /// A part that does not fit the one before it: in the shared mixer both need the same rate and number of channels.
    Unfit(SoundId),
}

struct Voice {
    id: VoiceId,
    tune: Tune,
    stored_volume: u8,
    params: VoiceParams,
    priority: i32,
    paused: bool,
    /// If it is speech.
    speech: Option<Recorded>,
    /// Only with the shared mixer.
    handle: Option<retro_audio::VoiceId>,
    /// What follows, in the shared mixer. Its stream takes the parts from here; for a sound that is no stream they start when
    /// it ends.
    line: Arc<Mutex<Line>>,
}

/// What follows on a voice of the shared mixer.
#[derive(Default)]
struct Line {
    next: VecDeque<Tune>,
    /// Fades out within so many frames, then this begins as a stream of its own: it may have another rate.
    change: Option<(Tune, usize)>,
    moved_on: usize,
}

impl Line {
    fn next(&mut self) -> Option<Tune> {
        let next = self.next.pop_front();
        self.moved_on += usize::from(next.is_some() && self.change.is_none());
        next
    }
}

enum Mixing {
    /// The loop runs as the only stream of the shared mixer, which then does nothing but hand it to the device.
    Original(Arc<Mutex<Table>>),
    Shared,
}

/// How far everything else has stepped back for speech.
#[derive(Default)]
struct Duck {
    /// By so many decibels at the most.
    music: f32,
    effects: f32,
    /// How much of the way, from 0 to 1.
    down: f32,
    /// Seconds since somebody spoke; `None` if nobody did since the level began.
    silent_for: Option<f32>,
}

impl Duck {
    const MUSIC: f32 = 8.0;
    /// Of both. In Gyro's house his machines are as loud as the nephew who speaks there; with this he stands 8 dB or more above music and machines together.
    const FOR_CLEAR_SPEECH: f32 = 10.0;
    /// Seconds for the whole way.
    const DOWN: f32 = 0.25;
    const UP: f32 = 1.0;
    /// It stays down through gaps this long, so that it does not pump between two sentences.
    const HOLD: f32 = 0.5;

    fn step(&mut self, speaks: bool) {
        /// The game makes 60 steps in a second.
        const STEP: f32 = 1.0 / 60.0;
        self.silent_for = if speaks { Some(0.0) } else { self.silent_for.map(|s| s + STEP) };
        let is_down = self.silent_for.is_some_and(|s| s < Self::HOLD);
        let way = if is_down { STEP / Self::DOWN } else { -STEP / Self::UP };
        self.down = (self.down + way).clamp(0.0, 1.0);
    }

    /// The factor for what goes down by so many decibels.
    fn gain(&self, depth: f32) -> f32 {
        10.0f32.powf(-self.down * depth / 20.0)
    }
}

pub struct Voices {
    engine: Engine,
    mixing: Mixing,
    sounds: HashMap<SoundId, (Tune, u8)>,
    /// Those of `sounds` that are speech.
    spoken: HashMap<SoundId, Recorded>,
    speech_volume: f32,
    /// Speech that was recorded quietly is raised.
    raises_speech: bool,
    duck: Duck,
    slots: Vec<Option<Voice>>,
    listener: Listener,
    paused: bool,
    halted: bool,
    /// All but this one are held: see [`Voices::hold`].
    held_but: Option<VoiceId>,
    said: VoiceReport,
    /// Voices mixed at once.
    limit: usize,
}

/// Parts of a piece of music, one after the other, for the shared mixer.
struct Parts {
    now: Tune,
    at: usize,
    line: Arc<Mutex<Line>>,
}

impl StreamSource for Parts {
    fn read(&mut self, out: &mut [f32]) -> usize {
        let channels = if self.now.stereo { 2 } else { 1 };
        let mut line = self.line.lock().unwrap();
        let fade = line.change.as_ref().map(|(_, left)| *left);
        let wanted = (out.len() / channels).min(fade.unwrap_or(usize::MAX));
        let mut done = 0;
        while done < wanted {
            let end = self.now.repeat.as_ref().map_or(self.now.end, |r| r.end);
            if self.at >= end {
                if let Some(next) = line.next() {
                    self.now = next;
                    self.at = 0;
                } else if let Some(repeat) = &self.now.repeat {
                    self.at = repeat.start;
                } else {
                    break;
                }
                continue;
            }
            let count = (end - self.at).min(wanted - done);
            let from = &self.now.samples[self.at * channels..][..count * channels];
            for (out, sample) in out[done * channels..].iter_mut().zip(from) {
                *out = f32::from(*sample) / 32768.0;
            }
            done += count;
            self.at += count;
        }
        if let Some((_, left)) = &mut line.change {
            // One second.
            let whole = self.now.rate as f32;
            for (i, frame) in out[..done * channels].chunks_exact_mut(channels).enumerate() {
                frame.iter_mut().for_each(|sample| *sample *= (*left - i) as f32 / whole);
            }
            *left -= done;
        }
        done
    }
}

/// The original's loop as a stream that never ends.
struct Loop {
    table: Arc<Mutex<Table>>,
    block: [[i16; 2]; original::BLOCK],
    used: usize,
}

impl StreamSource for Loop {
    fn read(&mut self, out: &mut [f32]) -> usize {
        for out in out.as_chunks_mut::<2>().0 {
            if self.used == self.block.len() {
                self.table.lock().unwrap().mix(&mut self.block);
                self.used = 0;
            }
            *out = self.block[self.used].map(|s| f32::from(s) / 32768.0);
            self.used += 1;
        }
        out.len() / 2
    }
}

impl Voices {
    /// The second half goes to an output device, or is rendered by hand in tests.
    /// `device_rate` is used unless the settings ask for the original's.
    pub fn new(settings: &Settings, device_rate: u32) -> (Self, Mixer) {
        let config = EngineConfig {
            sample_rate: if settings.coarse_mixing { original::RATE } else { device_rate },
            max_voices: SLOTS,
            // As it is, the shared mixer passes on a finished stream unchanged and divides mono like the original.
            pan_law: PanLaw::Linear,
            voice_stealing: false,
            reverb: false,
            ..Default::default()
        };
        let (engine, mixer) = Engine::new(config);
        let nothing = [Fixed(0); 3];
        let side = [Fixed::ONE, Fixed(0), Fixed(0)];
        let mut voices = Self {
            engine,
            mixing: Mixing::Shared,
            sounds: HashMap::new(),
            spoken: HashMap::new(),
            speech_volume: 1.0,
            raises_speech: false,
            duck: Duck::default(),
            slots: vec![],
            listener: Listener { pos: nothing, side },
            paused: false,
            halted: false,
            held_but: None,
            said: VoiceReport::default(),
            limit: 0,
        };
        if settings.coarse_mixing {
            let table = Arc::<Mutex<Table>>::default();
            let source = Loop { table: table.clone(), block: [[0; 2]; original::BLOCK], used: original::BLOCK };
            let options = retro_audio::VoiceParams::default();
            let stream = voices.engine.play_stream(source, Channels::Stereo, original::RATE, READ_AHEAD, options);
            stream.expect("the first voice of a new engine");
            voices.mixing = Mixing::Original(table);
        }
        voices.change_settings(settings);
        (voices, mixer)
    }

    /// Everything but the choice of the mixer, which needs a new [`Voices`].
    pub fn change_settings(&mut self, settings: &Settings) {
        self.limit = settings.voices.count();
        self.speech_volume = settings.speech_volume.gain();
        self.raises_speech = settings.clear_speech;
        self.duck.effects = if settings.clear_speech { Duck::FOR_CLEAR_SPEECH } else { 0.0 };
        self.duck.music = match (settings.duck_music, settings.clear_speech) {
            (false, _) => 0.0,
            (true, false) => Duck::MUSIC,
            (true, true) => Duck::FOR_CLEAR_SPEECH,
        };
        if let Mixing::Original(table) = &self.mixing {
            table.lock().unwrap().limit = self.limit;
        }
        // Fails only when the command queue is full, and then the next change sets it again.
        let _ = self.engine.set_master_volume(Volume::linear(settings.volume.gain()));
    }

    /// Adds or replaces a sound.
    pub fn load(&mut self, id: SoundId, sound: &Sound) -> Result<(), String> {
        let channels = usize::from(sound.channels);
        if !matches!(channels, 1 | 2) || sound.rate == 0 || !sound.samples.len().is_multiple_of(channels) {
            return Err(format!("{id:?}: {channels} channels, {} samples at {}", sound.samples.len(), sound.rate));
        }
        if sound.repeat.as_ref().is_some_and(|r| r.is_empty() || r.end > sound.samples.len() / channels) {
            return Err(format!("{id:?}: repeats {:?} of {} samples", sound.repeat, sound.samples.len()));
        }
        let samples = if sound.streamed && channels == 2 {
            sound.samples.as_chunks::<2>().0.iter().flat_map(|frame| law::decoded(*frame)).collect()
        } else {
            sound.samples.as_slice().into()
        };
        let tune = Tune {
            samples,
            stereo: channels == 2,
            rate: sound.rate,
            repeat: sound.repeat.clone(),
            end: sound.samples.len() / channels,
            streamed: sound.streamed,
        };
        self.sounds.insert(id, (tune, sound.volume));
        self.spoken.remove(&id);
        if sound.spoken {
            self.spoken.insert(id, Recorded::of(&sound.samples, channels, sound.rate));
        }
        if sound.streamed && !sound.spoken && matches!(self.mixing, Mixing::Shared) {
            self.join_rates(channels == 2);
        }
        Ok(())
    }

    /// The parts of a piece follow each other in one stream, which has one rate, but they can have two: `forest_chase` begins at 22050 and goes on
    /// at 44100. Which sounds are parts of one piece nobody says here, so all music gets the highest rate among it, now, while there is time.
    /// Music that takes over from other music needs none of this: it begins a stream of its own.
    fn join_rates(&mut self, stereo: bool) {
        let spoken = &self.spoken;
        let is_music = |(other, (tune, _)): &(&SoundId, &mut (Tune, u8))| {
            tune.streamed && tune.stereo == stereo && !spoken.contains_key(other)
        };
        let mut all: Vec<&mut Tune> = self.sounds.iter_mut().filter(is_music).map(|(_, (tune, _))| tune).collect();
        let highest = all.iter().map(|tune| tune.rate).max().expect("the one that was loaded");
        all.iter_mut().filter(|tune| tune.rate < highest).for_each(|tune| **tune = rate::raised(tune, highest));
    }

    /// Stops everything and forgets the sounds, when a level ends.
    pub fn unload_all(&mut self) {
        self.stop_all();
        self.sounds.clear();
        self.spoken.clear();
        self.duck = Duck { music: self.duck.music, effects: self.duck.effects, ..Duck::default() };
    }

    fn silence(&mut self, slot: usize) {
        let handle = self.slots[slot].take().and_then(|v| v.handle);
        if let Some(handle) = handle {
            let _ = self.engine.stop(handle);
        }
        if let Mixing::Original(table) = &self.mixing {
            table.lock().unwrap().slots[slot] = None;
        }
    }

    fn stop_all(&mut self) {
        for slot in 0..self.slots.len() {
            self.silence(slot);
        }
    }

    fn find(&mut self, id: VoiceId) -> Option<usize> {
        self.slots.iter().position(|s| s.as_ref().is_some_and(|v| v.id == id))
    }

    fn voice(&mut self, id: VoiceId) -> Option<&mut Voice> {
        self.slots.iter_mut().flatten().find(|v| v.id == id)
    }

    /// Carries out the commands of one step, in order. Call it once per step, also without commands: it keeps sound flowing.
    pub fn step(&mut self, commands: &[VoiceCommand]) -> Vec<Problem> {
        let mut problems = vec![];
        self.collect_ended(&mut problems);
        for command in commands {
            match command {
                VoiceCommand::Listener(listener) => self.listener = *listener,
                VoiceCommand::Start { voice, sound, params, priority } => {
                    problems.extend(self.start(*voice, *sound, *params, *priority).err());
                }
                VoiceCommand::Queue { voice, sound } => problems.extend(self.queue(*voice, *sound).err()),
                VoiceCommand::Change { voice, sound } => problems.extend(self.change(*voice, *sound).err()),
                VoiceCommand::Set { voice, params } => {
                    if let Some(voice) = self.voice(*voice) {
                        voice.params = *params;
                    }
                }
                VoiceCommand::Stop { voice } => {
                    if let Some(slot) = self.find(*voice) {
                        self.silence(slot);
                    }
                }
                VoiceCommand::Pause { voice } | VoiceCommand::Resume { voice } => {
                    let paused = matches!(command, VoiceCommand::Pause { .. });
                    if let Some(voice) = self.voice(*voice) {
                        voice.paused = paused;
                    }
                }
                VoiceCommand::PauseAll => self.paused = true,
                VoiceCommand::ResumeAll => self.paused = false,
                VoiceCommand::StopAll => self.stop_all(),
            }
        }
        let speaks = !self.paused && self.slots.iter().flatten().any(|v| {
            v.speech.is_some() && !self.is_held(v) && law::heard(&v.params, &self.listener).volume > original::TOO_QUIET
        });
        self.duck.step(speaks);
        self.apply();
        self.engine.update();
        problems
    }

    /// Halts everything while the player is somewhere else. What the game itself paused stays paused afterwards.
    pub fn halt(&mut self, halted: bool) {
        self.halted = halted;
        self.apply();
        self.engine.update();
    }

    /// Holds every voice but one, as the game does in its own pause, or lets them go again. What the game itself paused stays paused afterwards.
    pub fn hold(&mut self, but: Option<VoiceId>) {
        self.held_but = but;
        self.apply();
        self.engine.update();
    }

    fn is_held(&self, voice: &Voice) -> bool {
        voice.paused || self.held_but.is_some_and(|but| but != voice.id)
    }

    fn is_silent(&self) -> bool {
        self.paused || self.halted
    }

    /// What happened by itself since the last call. Ask before a step and record the answer with it.
    pub fn report(&mut self) -> VoiceReport {
        self.collect_ended(&mut vec![]);
        std::mem::take(&mut self.said)
    }

    fn start(&mut self, id: VoiceId, sound: SoundId, params: VoiceParams, priority: i32) -> Result<(), Problem> {
        let (tune, stored_volume) = self.sounds.get(&sound).ok_or(Problem::UnknownSound(sound))?.clone();
        let slot = match self.slots.iter().position(Option::is_none) {
            Some(free) => free,
            None if self.slots.len() < SLOTS => {
                self.slots.push(None);
                self.slots.len() - 1
            }
            None => return Err(Problem::NoFreeVoice(id)),
        };
        let line = Arc::default();
        let handle = match &self.mixing {
            Mixing::Shared => Some(self.play(&tune, &line).ok_or(Problem::NoFreeVoice(id))?),
            Mixing::Original(table) => {
                let slots = &mut table.lock().unwrap().slots;
                slots.resize_with(self.slots.len(), || None);
                slots[slot] = Some(original::Voice::new(tune.clone(), params.pitch, priority));
                None
            }
        };
        self.slots[slot] = Some(Voice { id, tune, stored_volume, params, priority, paused: false, speech: self.spoken.get(&sound).copied(), handle, line });
        Ok(())
    }

    /// Begins silent and halted in the shared mixer; [`Voices::apply`] sets loudness and lets it go within the same step.
    fn play(&mut self, tune: &Tune, line: &Arc<Mutex<Line>>) -> Option<retro_audio::VoiceId> {
        let channels = if tune.stereo { Channels::Stereo } else { Channels::Mono };
        let mut params = retro_audio::VoiceParams { volume: 0.0, ..Default::default() };
        if tune.streamed {
            let parts = Parts { now: tune.clone(), at: 0, line: line.clone() };
            let options = PlayOptions { params, paused: true, ..Default::default() };
            return self.engine.play_stream(parts, channels, tune.rate, READ_AHEAD, options).ok();
        }
        if let Some(repeat) = &tune.repeat {
            params.looping = true;
            (params.loop_start, params.loop_end) = (repeat.start, repeat.end);
        }
        let buffer = Arc::new(SoundBuffer::from_i16(&tune.samples, channels, tune.rate));
        self.engine.play(&buffer, PlayOptions { params, paused: true, ..Default::default() }).ok()
    }

    /// Whether a sound can follow in the stream of another one. The original's loop takes each as it is.
    fn fits(&self, voice: &Voice, next: &Tune) -> bool {
        matches!(self.mixing, Mixing::Original(_)) || (voice.tune.stereo, voice.tune.rate) == (next.stereo, next.rate)
    }

    fn queue(&mut self, id: VoiceId, sound: SoundId) -> Result<(), Problem> {
        let (tune, _) = self.sounds.get(&sound).ok_or(Problem::UnknownSound(sound))?.clone();
        let Some(slot) = self.find(id) else { return Ok(()) };
        let voice = self.slots[slot].as_ref().expect("just found");
        self.fits(voice, &tune).then_some(()).ok_or(Problem::Unfit(sound))?;
        match &self.mixing {
            Mixing::Shared => voice.line.lock().unwrap().next.push_back(tune),
            Mixing::Original(table) => {
                // It may just have ended; then the next report says so.
                if let Some(voice) = &mut table.lock().unwrap().slots[slot] {
                    voice.next.push_back(tune);
                }
            }
        }
        Ok(())
    }

    fn change(&mut self, id: VoiceId, sound: SoundId) -> Result<(), Problem> {
        let (tune, _) = self.sounds.get(&sound).ok_or(Problem::UnknownSound(sound))?.clone();
        let Some(slot) = self.find(id) else { return Ok(()) };
        let voice = self.slots[slot].as_ref().expect("just found");
        match &self.mixing {
            Mixing::Shared => {
                // One second.
                voice.line.lock().unwrap().change = Some((tune, voice.tune.rate as usize));
            }
            Mixing::Original(table) => {
                if let Some(voice) = &mut table.lock().unwrap().slots[slot] {
                    voice.change(tune);
                }
            }
        }
        Ok(())
    }

    /// Notes which voices went on to another sound.
    fn collect_moved(&mut self) {
        for (slot, voice) in self.slots.iter_mut().enumerate() {
            let Some(voice) = voice else { continue };
            let times = match &self.mixing {
                Mixing::Shared => std::mem::take(&mut voice.line.lock().unwrap().moved_on),
                Mixing::Original(table) => {
                    let mut table = table.lock().unwrap();
                    let Some(mixed) = &mut table.slots[slot] else { continue };
                    voice.tune = mixed.tune().clone();
                    std::mem::take(&mut mixed.moved_on)
                }
            };
            self.said.moved_on.extend(std::iter::repeat_n(voice.id, times));
        }
    }

    /// Frees the slots of voices that are over and lets the next part follow where the stream could not.
    fn collect_ended(&mut self, problems: &mut Vec<Problem>) {
        self.engine.update();
        for slot in 0..self.slots.len() {
            let Some(voice) = &self.slots[slot] else { continue };
            let playing = match (&self.mixing, voice.handle) {
                (Mixing::Original(table), _) => table.lock().unwrap().slots[slot].is_some(),
                (Mixing::Shared, handle) => handle.is_some_and(|h| self.engine.is_playing(h)),
            };
            if playing {
                continue;
            }
            let mut voice = self.slots[slot].take().expect("just looked at");
            let next = {
                let mut line = voice.line.lock().unwrap();
                match line.change.take() {
                    Some((tune, _)) => {
                        line.next.clear();
                        line.moved_on += 1;
                        Some(tune)
                    }
                    None => line.next(),
                }
            };
            if let Some(tune) = next {
                voice.handle = self.play(&tune, &voice.line);
                if voice.handle.is_some() {
                    voice.tune = tune;
                    self.slots[slot] = Some(voice);
                    continue;
                }
                problems.push(Problem::NoFreeVoice(voice.id));
            }
            self.said.ended.push(voice.id);
        }
        self.collect_moved();
    }

    /// Hands loudness, side, pitch and halts of all voices to the mixer.
    /// What the player's own settings make of a voice; the game does not know them. `ear` is how much of it reaches the louder side without them.
    fn wish(&self, voice: &Voice, ear: f32) -> f32 {
        match voice {
            Voice { speech: Some(recorded), .. } if self.raises_speech => self.speech_volume * recorded.raise(ear),
            Voice { speech: Some(_), .. } => self.speech_volume,
            v if v.tune.streamed => self.duck.gain(self.duck.music),
            _ => self.duck.gain(self.duck.effects),
        }
    }

    fn apply(&mut self) {
        let heard: Vec<Option<(u8, u8)>> = self
            .slots
            .iter()
            .map(|slot| {
                let v = slot.as_ref()?;
                let heard = law::heard(&v.params, &self.listener);
                let whole = v.tune.stereo && !v.tune.streamed;
                Some((law::voice_volume(heard.volume, v.stored_volume, whole), heard.pan))
            })
            .collect();
        if let Mixing::Original(table) = &self.mixing {
            let mut table = table.lock().unwrap();
            table.paused = self.is_silent();
            for ((slot, to), heard) in self.slots.iter().zip(&mut table.slots).zip(heard) {
                if let (Some(voice), Some(to), Some((volume, pan))) = (slot, to, heard) {
                    let [left, right] = law::gains(volume, pan, voice.tune.stereo);
                    let volume = (f32::from(volume) * self.wish(voice, left.max(right))).round().min(127.0) as u8;
                    (to.volume, to.pan, to.paused) = (volume, pan, self.is_held(voice));
                    to.set_pitch(voice.params.pitch);
                }
            }
            return;
        }
        let rank = |(slot, h): (&Option<Voice>, &Option<(u8, u8)>)| Some((slot.as_ref()?.priority, h.as_ref()?.0));
        let ranks: Vec<_> = self.slots.iter().zip(&heard).map(rank).collect();
        let chosen = original::chosen(&ranks, self.limit);
        for (index, slot) in self.slots.iter().enumerate() {
            let (Some(voice), Some((volume, pan))) = (slot, heard[index]) else { continue };
            let Some(handle) = voice.handle else { continue };
            let volume = if chosen.contains(&index) { volume } else { 0 };
            let [left, right] = law::gains(volume, pan, voice.tune.stereo);
            // The shared mixer divides a mono voice linearly, left = loudness * (1 - side) / 2, and leaves stereo whole.
            let loudness = if voice.tune.stereo { left } else { left + right };
            let side = if voice.tune.stereo || loudness == 0.0 { 0.0 } else { (right - left) / loudness };
            // A handle that has just ended is not an error: the next step reports it.
            let _ = self.engine.set_volume(handle, Volume::linear(loudness * self.wish(voice, left.max(right))));
            let _ = self.engine.set_pan(handle, side);
            let _ = self.engine.set_pitch(handle, voice.params.pitch.to_f32());
            let _ = self.engine.set_paused(handle, self.is_held(voice) || self.is_silent());
        }
    }
}
