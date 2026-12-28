//! Writes beside the game, and when it can. A disk can take a tenth of a second for a line, and the picture must not wait for that. While
//! it is full, what is still to be written is kept and tried again: a play with a hole in it cannot be repeated.

use std::io::{self, Write};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// Hours of play. Whoever has no room for so long gets a play that ends there.
const MOST: usize = 64 << 20;
const BETWEEN_TRIES: Duration = Duration::from_secs(1);

pub struct Patient {
    /// Since the last flush.
    new: Vec<u8>,
    parts: Option<Sender<Vec<u8>>>,
    thread: Option<JoinHandle<()>>,
}

impl Patient {
    pub fn new(out: impl Write + Send + 'static) -> Self {
        let (parts, to_do) = channel();
        Self { new: vec![], parts: Some(parts), thread: Some(std::thread::spawn(move || work(out, &to_do))) }
    }
}

fn work(mut out: impl Write, to_do: &Receiver<Vec<u8>>) {
    let mut waiting: Vec<u8> = vec![];
    let mut is_full = false;
    loop {
        let part = if is_full {
            to_do.recv_timeout(BETWEEN_TRIES)
        } else {
            to_do.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let is_over = part == Err(RecvTimeoutError::Disconnected);
        waiting.extend(part.unwrap_or_default());
        let failed = write_some(&mut out, &mut waiting);
        match (&failed, is_full) {
            (Some(why), false) => crate::tell!("the play waits until it can be written: {why}"),
            (None, true) => crate::tell!("the play is written again"),
            _ => {}
        }
        is_full = failed.is_some();
        // Whoever listens finds that nobody takes it any more.
        if is_over || waiting.len() > MOST {
            return;
        }
    }
}

/// Takes away what was written; says why the rest was not.
fn write_some(out: &mut impl Write, waiting: &mut Vec<u8>) -> Option<String> {
    let mut done = 0;
    let mut failed = None;
    while done < waiting.len() && failed.is_none() {
        match out.write(&waiting[done..]) {
            Ok(0) => failed = Some("nothing is taken".to_string()),
            Ok(n) => done += n,
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            Err(why) => failed = Some(why.to_string()),
        }
    }
    waiting.drain(..done);
    failed
}

impl Write for Patient {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.new.extend(bytes);
        Ok(bytes.len())
    }

    /// Never waits for the disk.
    fn flush(&mut self) -> io::Result<()> {
        if self.new.is_empty() {
            return Ok(());
        }
        let parts = self.parts.as_ref().expect("it is there until the end");
        parts.send(std::mem::take(&mut self.new)).map_err(|_| io::ErrorKind::StorageFull.into())
    }
}

/// However the program ends, what was noted is written.
impl Drop for Patient {
    fn drop(&mut self) {
        let _ = self.flush();
        self.parts = None;
        if self.thread.take().is_some_and(|t| t.join().is_err()) {
            crate::tell!("the writer of the play broke down");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Play, Recorder};
    use duck_seam::{StepCause, StepInput};
    use osp_engine::voice::VoiceReport;
    use std::sync::{Arc, Mutex};

    /// A disk with so much room.
    #[derive(Clone)]
    struct Small(Arc<Mutex<(Vec<u8>, usize)>>);

    impl Write for Small {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let (all, room) = &mut *self.0.lock().unwrap();
            let n = bytes.len().min(*room);
            *room -= n;
            all.extend(&bytes[..n]);
            if n == 0 { Err(io::ErrorKind::StorageFull.into()) } else { Ok(n) }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_full_disk_makes_no_hole_in_a_play() {
        let step = |i: u32| {
            let mut input = StepInput::default();
            input.press_key((i % 100) as u8);
            StepCause { input, step_ms: 16, picture: 1.0 / 60.0, lost_ms: 0, voices: VoiceReport::default(), now: Default::default(), can_write: true, own: Default::default() }
        };
        let steps: Vec<StepCause> = (0..400).map(step).collect();
        let disk = Small(Arc::new(Mutex::new((vec![], 700))));
        let read = || Play::parse(std::str::from_utf8(&disk.0.lock().unwrap().0).unwrap());
        let mut recorder = Recorder::begin(Patient::new(disk.clone()), &[]).unwrap();
        steps[..350].iter().for_each(|s| recorder.note(s, None).unwrap());
        while disk.0.lock().unwrap().1 > 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        // What is there is a play up to there.
        let cut = read().unwrap();
        assert!(!cut.is_whole && cut.steps == steps[..cut.steps.len()] && !cut.steps.is_empty());
        disk.0.lock().unwrap().1 = usize::MAX;
        steps[350..].iter().for_each(|s| recorder.note(s, None).unwrap());
        recorder.say("a script passed\nsomething over").unwrap();
        drop(recorder.end().unwrap());
        let whole = read().unwrap();
        assert!(whole.is_whole && whole.steps == steps);
    }
}
