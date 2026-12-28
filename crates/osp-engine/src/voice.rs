//! What the engine's sound part hands to the mixer, and what it may ask back.
//!
//! The engine owns the sound logic: events, priorities, which voice a sound gets, random choices, volume and pitch from
//! distance laws of the level. The mixer owns decoding, mixing, and the driver's law from 3D position to left and right.

/// A sound of the loaded banks, as numbered by the bank loader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SoundId(pub u32);

/// Chosen by the engine when it starts a sound; not used again while the sound is alive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId(pub u32);

/// Signed 16.16, the sound code's own number format. Kept exact so that a command stream compares bit for bit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fixed(pub i32);

impl Fixed {
    pub const ONE: Self = Self(0x10000);

    pub fn to_f32(self) -> f32 {
        self.0 as f32 / 65536.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Not in the world: `pan` 0 = left, 64 = middle, 127 = right.
    Flat { pan: u8 },
    World { pos: [Fixed; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceParams {
    /// Playback rate relative to the sample's own.
    pub pitch: Fixed,
    /// 0 to 127.
    pub volume: u8,
    pub place: Place,
    /// Near and far distance of the object that makes the sound; `None`: the mixer's own.
    pub range: Option<[Fixed; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listener {
    pub pos: [Fixed; 3],
    /// Unit vector towards the right: a sound there has pan 127.
    pub side: [Fixed; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VoiceCommand {
    Listener(Listener),
    /// Loop points and length belong to the sound itself.
    /// If more voices sound than the mixer plays at once (10 in the original), those of higher priority win, then louder ones.
    Start { voice: VoiceId, sound: SoundId, params: VoiceParams, priority: i32 },
    /// Starts `sound` on the same voice where the current one ends, without a gap (music parts).
    Queue { voice: VoiceId, sound: SoundId },
    /// Fades the voice out in one second, then starts `sound` on it at full volume. What was queued before is heard only as
    /// long as the fade lasts.
    Change { voice: VoiceId, sound: SoundId },
    Set { voice: VoiceId, params: VoiceParams },
    Stop { voice: VoiceId },
    Pause { voice: VoiceId },
    Resume { voice: VoiceId },
    PauseAll,
    ResumeAll,
    StopAll,
}

/// The only way back from the mixer. The engine frees ended voices, which decides whether a later sound still gets one. So
/// the answers are an input of the step like the pad and the time: read once before the step and recorded with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VoiceReport {
    /// Voices that ended by themselves since the last report, in ending order.
    pub ended: Vec<VoiceId>,
    /// Voices whose queued sound has begun, or the sound of a [`VoiceCommand::Change`]; not what is queued and begins while one
    /// is on its way.
    pub moved_on: Vec<VoiceId>,
}
